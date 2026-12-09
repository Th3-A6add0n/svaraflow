//! Resumable, checksummed downloads with an atomic install.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ureq::http;
use ureq::Agent;

use crate::error::{Error, Result};
use crate::manifest::PackFile;

/// Read and write size used by the download loop.
pub const DOWNLOAD_CHUNK_BYTES: usize = 64 * 1024;

/// Options for a download.
#[derive(Debug, Clone)]
pub struct DownloadOptions {
    /// Extra attempts after the first failure.
    pub retries: u32,
    /// Base delay between attempts; doubles each time.
    pub retry_backoff: Duration,
    /// Free space that must remain after the download, in bytes.
    pub min_free_bytes: u64,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        Self {
            retries: 3,
            retry_backoff: Duration::from_millis(250),
            min_free_bytes: 0,
        }
    }
}

/// Progress reported while bytes arrive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadProgress {
    /// Bytes already present in the partial file.
    pub downloaded: u64,
    /// Expected total from the manifest.
    pub total: u64,
}

/// SHA-256 of a file, as lowercase hexadecimal.
pub fn sha256_file(path: impl AsRef<Path>) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; DOWNLOAD_CHUNK_BYTES];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut value = path.as_os_str().to_os_string();
    value.push(suffix);
    PathBuf::from(value)
}

fn part_path(destination: &Path) -> PathBuf {
    with_suffix(destination, ".part")
}

fn meta_path(destination: &Path) -> PathBuf {
    with_suffix(destination, ".part.json")
}

#[derive(Debug, Serialize, Deserialize)]
struct PartMeta {
    url: String,
    size: u64,
    validator: Option<String>,
}

fn cleanup(part: &Path, meta: &Path) {
    let _ = fs::remove_file(part);
    let _ = fs::remove_file(meta);
}

fn agent() -> Agent {
    Agent::new_with_config(
        Agent::config_builder()
            .http_status_as_error(false)
            .timeout_per_read(Some(Duration::from_secs(30)))
            .build(),
    )
}

fn header_value(response: &http::Response<ureq::Body>, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

fn validator(response: &http::Response<ureq::Body>) -> Option<String> {
    header_value(response, "etag").or_else(|| header_value(response, "last-modified"))
}

fn parse_content_range(value: &str) -> Option<(u64, u64, Option<u64>)> {
    let rest = value.strip_prefix("bytes ")?;
    let (range, total) = rest.split_once('/')?;
    let (start, end) = range.split_once('-')?;
    let start = start.parse().ok()?;
    let end = end.parse().ok()?;
    let total = if total == "*" {
        None
    } else {
        Some(total.parse().ok()?)
    };
    Some((start, end, total))
}

enum Attempt {
    Retry(String),
    Fatal(Error),
}

impl From<Attempt> for Error {
    fn from(value: Attempt) -> Self {
        match value {
            Attempt::Retry(message) => Error::Http(message),
            Attempt::Fatal(error) => error,
        }
    }
}

fn write_meta(path: &Path, meta: &PartMeta) -> io::Result<()> {
    let bytes = serde_json::to_vec(meta).map_err(io::Error::other)?;
    let temporary = with_suffix(path, ".tmp");
    fs::write(&temporary, bytes)?;
    let _ = fs::remove_file(path);
    fs::rename(temporary, path)
}

fn read_state(part: &Path, meta_path: &Path, file: &PackFile) -> io::Result<(u64, Option<String>)> {
    if !part.exists() {
        return Ok((0, None));
    }
    let meta = fs::read(meta_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<PartMeta>(&bytes).ok());
    let Some(meta) = meta else {
        cleanup(part, meta_path);
        return Ok((0, None));
    };
    if meta.url != file.url || meta.size != file.size || meta.validator.is_none() {
        cleanup(part, meta_path);
        return Ok((0, None));
    }
    let length = fs::metadata(part)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    if length > file.size {
        cleanup(part, meta_path);
        return Ok((0, None));
    }
    Ok((length, meta.validator))
}

fn clean_cancel(part: &Path, meta: &Path) -> Attempt {
    cleanup(part, meta);
    Attempt::Fatal(Error::Cancelled)
}

fn attempt_once(
    file: &PackFile,
    part: &Path,
    meta_path: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(DownloadProgress),
) -> std::result::Result<(), Attempt> {
    if cancel.load(Ordering::Relaxed) {
        return Err(clean_cancel(part, meta_path));
    }

    let (mut offset, stored_validator) =
        read_state(part, meta_path, file).map_err(|error| Attempt::Fatal(Error::Io(error)))?;
    if offset >= file.size {
        // Already complete: respond to the verification below without a
        // pointless request.
        progress(DownloadProgress {
            downloaded: offset,
            total: file.size,
        });
        return Ok(());
    }

    let agent = agent();
    let mut request = agent.get(&file.url).header("Accept-Encoding", "identity");
    if offset > 0 {
        request = request.header("Range", &format!("bytes={offset}-"));
        if let Some(validator) = &stored_validator {
            request = request.header("If-Range", validator);
        }
    }

    let mut response = match request.call() {
        Ok(response) => response,
        Err(error) => return Err(Attempt::Retry(error.to_string())),
    };
    let status = response.status().as_u16();

    if status == 416 {
        cleanup(part, meta_path);
        return Err(Attempt::Retry(
            "server rejected the resume range (416)".to_string(),
        ));
    }
    if status != 200 && status != 206 {
        return Err(Attempt::Retry(format!("unexpected HTTP status {status}")));
    }

    let response_validator = validator(&response);
    if status == 206 {
        let content_range = header_value(&response, "content-range")
            .ok_or_else(|| Attempt::Retry("206 without Content-Range".to_string()))?;
        let (start, _end, total) = parse_content_range(&content_range)
            .ok_or_else(|| Attempt::Retry("malformed Content-Range".to_string()))?;
        if start != offset {
            cleanup(part, meta_path);
            return Err(Attempt::Retry(format!(
                "server resumed at {start}, expected {offset}"
            )));
        }
        if total.is_some_and(|total| total != file.size) {
            cleanup(part, meta_path);
            return Err(Attempt::Retry(
                "server file size does not match the manifest".to_string(),
            ));
        }
        if let (Some(stored), Some(current)) = (&stored_validator, &response_validator) {
            if stored != current {
                cleanup(part, meta_path);
                return Err(Attempt::Retry(
                    "server file changed since the partial download".to_string(),
                ));
            }
        }
    } else {
        // A full response restarts the file.
        offset = 0;
    }

    let mut options = OpenOptions::new();
    options.create(true).write(true);
    if offset == 0 {
        options.truncate(true);
    } else {
        options.append(true);
    }
    let mut output = options
        .open(part)
        .map_err(|error| Attempt::Fatal(Error::Io(error)))?;

    // Write the validator sidecar before the body so a process kill during
    // the transfer leaves a resumable `.part` plus its validator.
    write_meta(
        meta_path,
        &PartMeta {
            url: file.url.clone(),
            size: file.size,
            validator: response_validator.clone(),
        },
    )
    .map_err(|error| Attempt::Fatal(Error::Io(error)))?;

    progress(DownloadProgress {
        downloaded: offset,
        total: file.size,
    });

    let mut reader = response.body_mut().as_reader();
    let mut buffer = vec![0_u8; DOWNLOAD_CHUNK_BYTES];
    let mut written = offset;
    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(output);
            return Err(clean_cancel(part, meta_path));
        }
        let read = match reader.read(&mut buffer) {
            Ok(read) => read,
            Err(error) => return Err(Attempt::Retry(format!("read failed: {error}"))),
        };
        if read == 0 {
            break;
        }
        written = written.saturating_add(read as u64);
        if written > file.size {
            drop(output);
            cleanup(part, meta_path);
            return Err(Attempt::Fatal(Error::SizeMismatch {
                expected: file.size,
                actual: written,
            }));
        }
        if let Err(error) = output.write_all(&buffer[..read]) {
            drop(output);
            cleanup(part, meta_path);
            return Err(Attempt::Fatal(Error::Io(error)));
        }
        progress(DownloadProgress {
            downloaded: written,
            total: file.size,
        });
    }
    if let Err(error) = output.flush() {
        return Err(Attempt::Fatal(Error::Io(error)));
    }
    drop(output);

    if written < file.size {
        return Err(Attempt::Retry(format!(
            "short response: {written} of {} bytes",
            file.size
        )));
    }
    Ok(())
}

/// Verify a completed part file and install it.
///
/// `after_hash` runs after the SHA-256 is computed and before the post-hash
/// cancellation check. The product passes an empty closure; the regression
/// test uses it to flip `cancel` at exactly that boundary.
pub fn verify_and_install(
    file: &PackFile,
    part: &Path,
    destination: &Path,
    meta: &Path,
    cancel: &AtomicBool,
    after_hash: &mut dyn FnMut(),
) -> Result<()> {
    let actual_hash = sha256_file(part)?;
    after_hash();
    if cancel.load(Ordering::Relaxed) {
        cleanup(part, meta);
        return Err(Error::Cancelled);
    }
    if !actual_hash.eq_ignore_ascii_case(&file.sha256) {
        cleanup(part, meta);
        return Err(Error::ChecksumMismatch {
            expected: file.sha256.clone(),
            actual: actual_hash,
        });
    }
    if cancel.load(Ordering::Relaxed) {
        cleanup(part, meta);
        return Err(Error::Cancelled);
    }
    install(part, destination)?;
    let _ = fs::remove_file(meta);
    Ok(())
}

fn install(part: &Path, destination: &Path) -> Result<()> {
    if !destination.exists() {
        fs::rename(part, destination)?;
        return Ok(());
    }
    let backup = with_suffix(destination, ".old");
    let _ = fs::remove_file(&backup);
    fs::rename(destination, &backup)?;
    match fs::rename(part, destination) {
        Ok(()) => {
            let _ = fs::remove_file(&backup);
            Ok(())
        }
        Err(error) => {
            let _ = fs::rename(&backup, destination);
            Err(Error::Io(error))
        }
    }
}

/// Download `file` to `destination`.
///
/// The transfer uses a `<destination>.part` file and an ETag or Last-Modified
/// validator stored in `<destination>.part.json`. Interrupted transfers resume
/// with an HTTP Range request; a server that ignores Range restarts cleanly, a
/// server whose file changed invalidates the partial file, and a 416 response
/// restarts from zero. Three retries with exponential backoff are made by
/// default. Free disk space is checked first. `progress` is called after each
/// chunk and `cancel` stops the transfer, removing the partial file.
///
/// The file is never installed before its SHA-256 matches the manifest. A
/// checksum mismatch removes the partial file and leaves any existing
/// destination untouched. The install renames the verified file into place.
pub fn download(
    file: &PackFile,
    destination: impl AsRef<Path>,
    options: &DownloadOptions,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(DownloadProgress),
) -> Result<()> {
    let destination = destination.as_ref();
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    let parent = destination.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let available = fs4::available_space(parent)?;
    let needed = file.size.saturating_add(options.min_free_bytes);
    if available < needed {
        return Err(Error::DiskFull { needed, available });
    }

    let part = part_path(destination);
    let meta = meta_path(destination);
    let mut last_error = String::new();
    let attempts = options.retries.saturating_add(1);

    for attempt in 0..attempts {
        let outcome = attempt_once(file, &part, &meta, cancel, progress);
        match outcome {
            Ok(()) => {
                if cancel.load(Ordering::Relaxed) {
                    cleanup(&part, &meta);
                    return Err(Error::Cancelled);
                }
                let actual = fs::metadata(&part).map(|value| value.len()).unwrap_or(0);
                if actual != file.size {
                    last_error = format!("size mismatch: {} of {} bytes", actual, file.size);
                } else {
                    verify_and_install(file, &part, destination, &meta, cancel, &mut || {})?;
                    return Ok(());
                }
            }
            Err(Attempt::Retry(message)) => last_error = message,
            Err(Attempt::Fatal(error)) => return Err(error),
        }

        if attempt + 1 < attempts {
            let factor = 1_u32 << attempt.min(10);
            std::thread::sleep(options.retry_backoff.saturating_mul(factor));
        }
    }

    Err(Error::TooManyRetries {
        attempts,
        last: last_error,
    })
}

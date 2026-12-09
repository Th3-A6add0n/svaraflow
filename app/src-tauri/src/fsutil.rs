//! Atomic text writes shared by the desktop shell.
//!
//! Every temporary file is created with `create_new(true)` under a unique
//! suffix so a pre-created symlink or file cannot be followed. On Unix the
//! temporary file is restricted to the owner (0600); the renamed destination
//! keeps that mode. A failed write or rename removes the temporary file.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(1);
const ATTEMPTS: u32 = 32;

fn temporary_path(path: &Path, attempt: u32) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(
        ".tmp-{}-{}-{attempt}",
        std::process::id(),
        TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    PathBuf::from(name)
}

/// Write `bytes` to a fresh temporary file and rename it over `path`.
///
/// The parent folder is created. Creation retries with a new suffix when a
/// name already exists. The temporary file is removed when writing or
/// renaming fails, and the destination is never left half-written.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "the path has no parent folder")
    })?;
    fs::create_dir_all(parent)?;
    let mut last_collision = None;
    for attempt in 0..ATTEMPTS {
        let temporary = temporary_path(path, attempt);
        let mut file = match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                last_collision = Some(error);
                continue;
            }
            Err(error) => return Err(error),
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Err(error) = file.set_permissions(fs::Permissions::from_mode(0o600)) {
                drop(file);
                let _ = fs::remove_file(&temporary);
                return Err(error);
            }
        }
        let written = file.write_all(bytes).and_then(|_| file.sync_all());
        drop(file);
        if let Err(error) = written {
            let _ = fs::remove_file(&temporary);
            return Err(error);
        }
        return match fs::rename(&temporary, path) {
            Ok(()) => Ok(()),
            Err(error) => {
                let _ = fs::remove_file(&temporary);
                Err(error)
            }
        };
    }
    Err(last_collision.unwrap_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "no unique temporary file name was available",
        )
    }))
}

#[cfg(test)]
#[path = "../../../tests/app/fsutil_tests.rs"]
mod tests;

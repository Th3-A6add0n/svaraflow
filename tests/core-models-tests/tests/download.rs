//! Download tests against a local HTTP server only.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use core_models::{download, sha256_file, DownloadOptions, DownloadProgress, Error, PackFile};
use sha2::{Digest, Sha256};
use tempfile::tempdir;
use tiny_http::{Header, Response as HttpResponse, Server};

#[derive(Debug, Clone)]
struct SeenRequest {
    path: String,
    range: Option<String>,
    if_range: Option<String>,
}

#[derive(Debug, Clone)]
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Reply {
    fn ok(body: Vec<u8>, headers: Vec<(String, String)>) -> Self {
        Self {
            status: 200,
            headers,
            body,
        }
    }
}

struct TestServer {
    base: String,
    stop: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
    log: Arc<Mutex<Vec<SeenRequest>>>,
}

impl TestServer {
    fn start(handler: impl Fn(&SeenRequest) -> Reply + Send + Sync + 'static) -> Self {
        let server = Server::http("127.0.0.1:0").expect("start test server");
        let base = format!("http://{}", server.server_addr());
        let stop = Arc::new(AtomicBool::new(false));
        let log = Arc::new(Mutex::new(Vec::new()));
        let thread_stop = Arc::clone(&stop);
        let thread_log = Arc::clone(&log);
        let join = thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match server.recv_timeout(Duration::from_millis(25)) {
                    Ok(Some(request)) => {
                        let seen = SeenRequest {
                            path: request.url().to_owned(),
                            range: header(&request, "Range"),
                            if_range: header(&request, "If-Range"),
                        };
                        thread_log.lock().expect("log lock").push(seen.clone());
                        let reply = handler(&seen);
                        let mut response =
                            HttpResponse::from_data(reply.body).with_status_code(reply.status);
                        for (name, value) in reply.headers {
                            if let Ok(header) =
                                Header::from_bytes(name.as_bytes(), value.as_bytes())
                            {
                                response.add_header(header);
                            }
                        }
                        let _ = request.respond(response);
                    }
                    Ok(None) => {}
                    Err(_) => break,
                }
            }
        });
        Self {
            base,
            stop,
            join: Some(join),
            log,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    fn requests(&self) -> Vec<SeenRequest> {
        self.log.lock().expect("log lock").clone()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn header(request: &tiny_http::Request, name: &str) -> Option<String> {
    request
        .headers()
        .iter()
        .find(|header| header.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|header| header.value.as_str().to_owned())
}

fn digest_hex(body: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(body);
    format!("{:x}", hasher.finalize())
}

fn pack_file(url: String, body: &[u8]) -> PackFile {
    PackFile {
        url,
        size: body.len() as u64,
        sha256: digest_hex(body),
    }
}

fn part_of(destination: &Path) -> PathBuf {
    let mut value = destination.as_os_str().to_os_string();
    value.push(".part");
    PathBuf::from(value)
}

fn meta_of(destination: &Path) -> PathBuf {
    let mut value = destination.as_os_str().to_os_string();
    value.push(".part.json");
    PathBuf::from(value)
}

fn seed_part(destination: &Path, file: &PackFile, body: &[u8], take: usize, validator: &str) {
    fs::write(part_of(destination), &body[..take]).expect("write part");
    fs::write(
        meta_of(destination),
        serde_json::json!({
            "url": file.url,
            "size": file.size,
            "validator": validator,
        })
        .to_string(),
    )
    .expect("write meta");
}

fn options() -> DownloadOptions {
    DownloadOptions {
        retries: 1,
        retry_backoff: Duration::from_millis(1),
        min_free_bytes: 0,
    }
}

fn range_reply(request: &SeenRequest, body: &[u8], etag: &str) -> Reply {
    range_reply_with(request, body, &[("ETag".to_string(), etag.to_string())])
}

fn range_reply_with(
    request: &SeenRequest,
    body: &[u8],
    extra_headers: &[(String, String)],
) -> Reply {
    let mut headers = extra_headers.to_vec();
    headers.push(("Accept-Ranges".to_string(), "bytes".to_string()));
    if let Some(range) = &request.range {
        if let Some(if_range) = &request.if_range {
            let expected = extra_headers
                .iter()
                .find(|(name, _)| {
                    name.eq_ignore_ascii_case("ETag") || name.eq_ignore_ascii_case("Last-Modified")
                })
                .map(|(_, value)| value.as_str());
            if expected.is_some_and(|value| value != if_range) {
                return Reply::ok(body.to_vec(), headers);
            }
        }
        let start: usize = range
            .strip_prefix("bytes=")
            .and_then(|value| value.strip_suffix('-'))
            .and_then(|value| value.parse().ok())
            .expect("test range");
        if start >= body.len() {
            return Reply {
                status: 416,
                headers,
                body: Vec::new(),
            };
        }
        headers.push((
            "Content-Range".to_string(),
            format!("bytes {start}-{}/{}", body.len() - 1, body.len()),
        ));
        return Reply {
            status: 206,
            headers,
            body: body[start..].to_vec(),
        };
    }
    Reply::ok(body.to_vec(), headers)
}

#[test]
fn downloads_a_file() {
    let body = vec![7_u8; 200_000];
    let server = TestServer::start({
        let body = body.clone();
        move |request| range_reply(request, &body, "\"v1\"")
    });
    let file = pack_file(server.url("/model.bin"), &body);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    let cancel = AtomicBool::new(false);
    let mut updates: Vec<DownloadProgress> = Vec::new();

    download(&file, &destination, &options(), &cancel, &mut |progress| {
        updates.push(progress)
    })
    .expect("download");

    assert_eq!(fs::read(&destination).expect("read"), body);
    assert!(!part_of(&destination).exists());
    assert!(!meta_of(&destination).exists());
    assert_eq!(
        updates.last().copied(),
        Some(DownloadProgress {
            downloaded: body.len() as u64,
            total: body.len() as u64
        })
    );
    assert_eq!(sha256_file(&destination).expect("hash"), file.sha256);
}

#[test]
fn resumes_after_a_killed_transfer() {
    let body = (0..300_000_u32)
        .map(|value| (value % 251) as u8)
        .collect::<Vec<_>>();
    let server = TestServer::start({
        let body = body.clone();
        move |request| range_reply(request, &body, "\"v1\"")
    });
    let file = pack_file(server.url("/model.bin"), &body);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    seed_part(&destination, &file, &body, 120_000, "\"v1\"");

    let cancel = AtomicBool::new(false);
    download(&file, &destination, &options(), &cancel, &mut |_| {}).expect("download");

    assert_eq!(fs::read(&destination).expect("read"), body);
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].range.as_deref(), Some("bytes=120000-"));
    assert_eq!(requests[0].if_range.as_deref(), Some("\"v1\""));
}

#[test]
fn resumes_with_a_last_modified_validator() {
    let body = vec![3_u8; 90_000];
    let server = TestServer::start({
        let body = body.clone();
        move |request| {
            range_reply_with(
                request,
                &body,
                &[(
                    "Last-Modified".to_string(),
                    "Wed, 08 Dec 2026 00:00:00 GMT".to_string(),
                )],
            )
        }
    });
    let file = pack_file(server.url("/model.bin"), &body);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    seed_part(
        &destination,
        &file,
        &body,
        30_000,
        "Wed, 08 Dec 2026 00:00:00 GMT",
    );

    let cancel = AtomicBool::new(false);
    download(&file, &destination, &options(), &cancel, &mut |_| {}).expect("download");
    assert_eq!(fs::read(&destination).expect("read"), body);
    let requests = server.requests();
    assert_eq!(requests[0].range.as_deref(), Some("bytes=30000-"));
    assert_eq!(
        requests[0].if_range.as_deref(),
        Some("Wed, 08 Dec 2026 00:00:00 GMT")
    );
}

#[test]
fn verifies_a_complete_part_without_a_request() {
    let body = vec![4_u8; 40_000];
    let file = pack_file("http://127.0.0.1:9/unreachable".to_string(), &body);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    seed_part(&destination, &file, &body, body.len(), "\"v1\"");

    let cancel = AtomicBool::new(false);
    download(&file, &destination, &options(), &cancel, &mut |_| {}).expect("download");
    assert_eq!(fs::read(&destination).expect("read"), body);
    assert!(!part_of(&destination).exists());
    assert!(!meta_of(&destination).exists());
}

#[test]
fn a_missing_validator_sidecar_restarts_the_part() {
    let body = vec![5_u8; 50_000];
    let server = TestServer::start({
        let body = body.clone();
        move |request| range_reply(request, &body, "\"v1\"")
    });
    let file = pack_file(server.url("/model.bin"), &body);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    fs::write(part_of(&destination), &body[..20_000]).expect("part");

    let cancel = AtomicBool::new(false);
    download(&file, &destination, &options(), &cancel, &mut |_| {}).expect("download");
    assert_eq!(fs::read(&destination).expect("read"), body);
    assert!(server.requests()[0].range.is_none());
}

fn read_request(stream: &mut TcpStream) -> String {
    let mut data = Vec::new();
    let mut buffer = [0_u8; 1024];
    loop {
        let read = stream.read(&mut buffer).expect("read request");
        if read == 0 {
            break;
        }
        data.extend_from_slice(&buffer[..read]);
        if data.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
    }
    String::from_utf8_lossy(&data).into_owned()
}

#[test]
fn resumes_after_a_killed_mid_body_transfer() {
    let body: Vec<u8> = (0..100_000_u32).map(|value| (value % 251) as u8).collect();
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("address");
    let file = pack_file(format!("http://{address}/model.bin"), &body);
    let server_body = body.clone();
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    let server = thread::spawn(move || {
        let body = server_body;
        let half = body.len() / 2;
        let (mut first, _) = listener.accept().expect("first connection");
        let request = read_request(&mut first);
        assert!(request.starts_with("GET /model.bin"));
        let headers = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
            body.len()
        );
        first.write_all(headers.as_bytes()).expect("headers");
        first.write_all(&body[..half]).expect("partial body");
        drop(first);

        let (mut second, _) = listener.accept().expect("second connection");
        let request = read_request(&mut second);
        assert!(
            request
                .to_lowercase()
                .contains(&format!("range: bytes={half}-")),
            "second request did not resume: {request}"
        );
        assert!(
            request.to_lowercase().contains("if-range: \"v1\""),
            "second request lost its validator: {request}"
        );
        let rest = &body[half..];
        let headers = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
            rest.len(),
            half,
            body.len() - 1,
            body.len()
        );
        second.write_all(headers.as_bytes()).expect("headers");
        second.write_all(rest).expect("rest");
    });

    let cancel = AtomicBool::new(false);
    download(&file, &destination, &options(), &cancel, &mut |_| {}).expect("download");
    server.join().expect("server");
    assert_eq!(fs::read(&destination).expect("read"), body);
}

#[test]
fn default_options_make_four_attempts() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let server = TestServer::start({
        let attempts = Arc::clone(&attempts);
        move |_request| {
            attempts.fetch_add(1, Ordering::SeqCst);
            Reply {
                status: 500,
                headers: Vec::new(),
                body: Vec::new(),
            }
        }
    });
    let file = pack_file(server.url("/model.bin"), &[1_u8; 10]);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    let cancel = AtomicBool::new(false);
    let config = DownloadOptions {
        retry_backoff: Duration::from_millis(1),
        ..DownloadOptions::default()
    };
    let error =
        download(&file, &destination, &config, &cancel, &mut |_| {}).expect_err("always fails");
    assert!(
        matches!(error, Error::TooManyRetries { attempts: 4, .. }),
        "{error:?}"
    );
    assert_eq!(attempts.load(Ordering::SeqCst), 4);
}

#[test]
fn cancelling_mid_transfer_cleans_the_partial_file() {
    let body = vec![7_u8; 512_000];
    let server = TestServer::start({
        let body = body.clone();
        move |request| range_reply(request, &body, "\"v1\"")
    });
    let file = pack_file(server.url("/model.bin"), &body);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    let cancel = AtomicBool::new(false);
    let cancel_ref = &cancel;
    let error = download(&file, &destination, &options(), &cancel, &mut |progress| {
        if progress.downloaded >= 64 * 1024 {
            cancel_ref.store(true, Ordering::SeqCst);
        }
    })
    .expect_err("cancelled");
    assert!(matches!(error, Error::Cancelled), "{error:?}");
    assert!(!part_of(&destination).exists());
    assert!(!meta_of(&destination).exists());
    assert!(!destination.exists());
}

#[test]
fn a_changed_validator_on_a_206_restarts_the_part() {
    let body: Vec<u8> = (0..80_000_u32).map(|value| (value % 253) as u8).collect();
    let server = TestServer::start({
        let body = body.clone();
        move |request| {
            if let Some(range) = &request.range {
                let start: usize = range
                    .strip_prefix("bytes=")
                    .and_then(|value| value.strip_suffix('-'))
                    .and_then(|value| value.parse().ok())
                    .expect("range");
                let rest = &body[start..];
                Reply {
                    status: 206,
                    headers: vec![
                        ("ETag".to_string(), "\"v2\"".to_string()),
                        (
                            "Content-Range".to_string(),
                            format!("bytes {start}-{}/{}", body.len() - 1, body.len()),
                        ),
                    ],
                    body: rest.to_vec(),
                }
            } else {
                range_reply(request, &body, "\"v2\"")
            }
        }
    });
    let file = pack_file(server.url("/model.bin"), &body);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    seed_part(&destination, &file, &body, 20_000, "\"v1\"");
    let cancel = AtomicBool::new(false);
    download(&file, &destination, &options(), &cancel, &mut |_| {}).expect("download");
    assert_eq!(fs::read(&destination).expect("read"), body);
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn a_successful_download_replaces_an_existing_file() {
    let body = vec![6_u8; 30_000];
    let server = TestServer::start({
        let body = body.clone();
        move |request| range_reply(request, &body, "\"v1\"")
    });
    let file = pack_file(server.url("/model.bin"), &body);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    fs::write(&destination, b"old file").expect("seed");
    let cancel = AtomicBool::new(false);
    download(&file, &destination, &options(), &cancel, &mut |_| {}).expect("download");
    assert_eq!(fs::read(&destination).expect("read"), body);
    assert!(!part_of(&destination).exists());
    assert!(!meta_of(&destination).exists());
    let mut old = destination.as_os_str().to_os_string();
    old.push(".old");
    assert!(!PathBuf::from(old).exists());
}

#[test]
fn restarts_when_the_server_ignores_range() {
    let body = vec![3_u8; 100_000];
    let server = TestServer::start({
        let body = body.clone();
        move |_request| {
            Reply::ok(
                body.clone(),
                vec![
                    ("ETag".to_string(), "\"v1\"".to_string()),
                    ("Accept-Ranges".to_string(), "none".to_string()),
                ],
            )
        }
    });
    let file = pack_file(server.url("/model.bin"), &body);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    seed_part(&destination, &file, &body, 40_000, "\"v1\"");

    let cancel = AtomicBool::new(false);
    download(&file, &destination, &options(), &cancel, &mut |_| {}).expect("download");
    assert_eq!(fs::read(&destination).expect("read"), body);
}

#[test]
fn a_changed_server_file_invalidates_the_part() {
    let old = vec![1_u8; 80_000];
    let new = vec![2_u8; 90_000];
    let server = TestServer::start({
        let new = new.clone();
        move |request| range_reply(request, &new, "\"v2\"")
    });
    let file = pack_file(server.url("/model.bin"), &new);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    seed_part(&destination, &file, &old, 40_000, "\"v1\"");

    let cancel = AtomicBool::new(false);
    download(&file, &destination, &options(), &cancel, &mut |_| {}).expect("download");

    assert_eq!(fs::read(&destination).expect("read"), new);
    let requests = server.requests();
    assert_eq!(requests[0].if_range.as_deref(), Some("\"v1\""));
}

#[test]
fn a_416_response_restarts_the_download() {
    let body = vec![9_u8; 50_000];
    let server = TestServer::start({
        let body = body.clone();
        move |request| {
            if request.range.is_some() {
                Reply {
                    status: 416,
                    headers: vec![("ETag".to_string(), "\"v1\"".to_string())],
                    body: Vec::new(),
                }
            } else {
                range_reply(request, &body, "\"v1\"")
            }
        }
    });
    let file = pack_file(server.url("/model.bin"), &body);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    seed_part(&destination, &file, &body, 20_000, "\"v1\"");

    let cancel = AtomicBool::new(false);
    download(&file, &destination, &options(), &cancel, &mut |_| {}).expect("download");
    assert_eq!(fs::read(&destination).expect("read"), body);
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn follows_redirects() {
    let body = vec![5_u8; 20_000];
    let server = TestServer::start({
        let body = body.clone();
        move |request| {
            if request.path == "/redirect" {
                Reply {
                    status: 302,
                    headers: vec![("Location".to_string(), "/file".to_string())],
                    body: Vec::new(),
                }
            } else {
                range_reply(request, &body, "\"v1\"")
            }
        }
    });
    let file = pack_file(server.url("/redirect"), &body);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");

    let cancel = AtomicBool::new(false);
    download(&file, &destination, &options(), &cancel, &mut |_| {}).expect("download");
    assert_eq!(fs::read(&destination).expect("read"), body);
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn rejects_a_wrong_checksum_and_keeps_the_good_file() {
    let body = vec![4_u8; 30_000];
    let server = TestServer::start({
        let body = body.clone();
        move |request| range_reply(request, &body, "\"v1\"")
    });
    let mut file = pack_file(server.url("/model.bin"), &body);
    file.sha256 = "0".repeat(64);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    fs::write(&destination, b"good existing file").expect("seed destination");

    let cancel = AtomicBool::new(false);
    let error = download(&file, &destination, &options(), &cancel, &mut |_| {})
        .expect_err("checksum must fail");
    assert!(matches!(error, Error::ChecksumMismatch { .. }), "{error:?}");
    assert_eq!(
        fs::read(&destination).expect("read"),
        b"good existing file".to_vec()
    );
    assert!(!part_of(&destination).exists());
    assert!(!meta_of(&destination).exists());
}

#[test]
fn reports_disk_full_before_creating_files() {
    let file = PackFile {
        url: "http://127.0.0.1:9/never".to_string(),
        size: 100,
        sha256: "a".repeat(64),
    };
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    let mut config = options();
    config.min_free_bytes = u64::MAX;
    let cancel = AtomicBool::new(false);

    let error =
        download(&file, &destination, &config, &cancel, &mut |_| {}).expect_err("disk full");
    assert!(matches!(error, Error::DiskFull { .. }), "{error:?}");
    assert!(!part_of(&destination).exists());
}

#[test]
fn retries_a_server_error_with_backoff() {
    let body = vec![8_u8; 10_000];
    let attempts = Arc::new(AtomicUsize::new(0));
    let server = TestServer::start({
        let body = body.clone();
        let attempts = Arc::clone(&attempts);
        move |request| {
            if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                Reply {
                    status: 500,
                    headers: Vec::new(),
                    body: Vec::new(),
                }
            } else {
                range_reply(request, &body, "\"v1\"")
            }
        }
    });
    let file = pack_file(server.url("/model.bin"), &body);
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    let cancel = AtomicBool::new(false);

    download(&file, &destination, &options(), &cancel, &mut |_| {}).expect("retry succeeds");
    assert_eq!(fs::read(&destination).expect("read"), body);
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
}

#[test]
fn cancellation_leaves_no_partial_file() {
    let file = PackFile {
        url: "http://127.0.0.1:9/never".to_string(),
        size: 10,
        sha256: "a".repeat(64),
    };
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    let cancel = AtomicBool::new(true);

    let error =
        download(&file, &destination, &options(), &cancel, &mut |_| {}).expect_err("cancelled");
    assert!(matches!(error, Error::Cancelled), "{error:?}");
    assert!(!part_of(&destination).exists());
}

#[test]
fn rejects_a_response_larger_than_the_manifest() {
    let body = vec![6_u8; 20_000];
    let server = TestServer::start({
        let body = body.clone();
        move |request| range_reply(request, &body, "\"v1\"")
    });
    let mut file = pack_file(server.url("/model.bin"), &body);
    file.size = 1_000;
    let directory = tempdir().expect("temp dir");
    let destination = directory.path().join("model.bin");
    let cancel = AtomicBool::new(false);

    let error = download(&file, &destination, &options(), &cancel, &mut |_| {})
        .expect_err("oversized response");
    assert!(matches!(error, Error::SizeMismatch { .. }), "{error:?}");
    assert!(!destination.exists());
    assert!(!part_of(&destination).exists());
}

#[test]
fn downloads_different_files_concurrently() {
    let first_body = vec![1_u8; 80_000];
    let second_body = vec![2_u8; 120_000];
    let server = TestServer::start({
        let first_body = first_body.clone();
        let second_body = second_body.clone();
        move |request| match request.path.as_str() {
            "/first" => range_reply(request, &first_body, "\"first\""),
            "/second" => range_reply(request, &second_body, "\"second\""),
            _ => Reply {
                status: 404,
                headers: Vec::new(),
                body: Vec::new(),
            },
        }
    });
    let first_file = pack_file(server.url("/first"), &first_body);
    let second_file = pack_file(server.url("/second"), &second_body);
    let directory = tempdir().expect("temp dir");
    let first_destination = directory.path().join("first.bin");
    let second_destination = directory.path().join("second.bin");

    let first = thread::spawn({
        let destination = first_destination.clone();
        move || {
            let cancel = AtomicBool::new(false);
            download(&first_file, &destination, &options(), &cancel, &mut |_| {})
        }
    });
    let second = thread::spawn({
        let destination = second_destination.clone();
        move || {
            let cancel = AtomicBool::new(false);
            download(&second_file, &destination, &options(), &cancel, &mut |_| {})
        }
    });

    first.join().expect("first thread").expect("first download");
    second
        .join()
        .expect("second thread")
        .expect("second download");
    assert_eq!(
        fs::read(&first_destination).expect("read first"),
        first_body
    );
    assert_eq!(
        fs::read(&second_destination).expect("read second"),
        second_body
    );
}

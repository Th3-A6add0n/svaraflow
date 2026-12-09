//! Tests for the Tauri model catalog, model folder resolver and downloads.

use super::*;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use core_models::{MinimumHardware, PackFile, PackLicense, PackManifest};

const HELLO_SHA256: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

fn temp_dir(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "svaraflow-models-{name}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn hello_pack(url: String, hash: &str) -> PackManifest {
    PackManifest {
        id: "test-pack".to_string(),
        name: "Test".to_string(),
        kind: core_models::PackKind::Speech,
        engine: core_models::PackEngine::WhisperCpp,
        files: vec![PackFile {
            url,
            size: 5,
            sha256: hash.to_string(),
        }],
        license: PackLicense {
            name: "MIT".to_string(),
            text: "Test licence text".to_string(),
            url: Some("https://example.com/licence".to_string()),
        },
        attribution: "Test pack".to_string(),
        languages: vec!["en".to_string()],
        minimum_hardware: MinimumHardware {
            ram_mb: 1,
            vram_mb: None,
            disk_mb: 1,
        },
        is_default: false,
    }
}

fn serve_slowly(body: Vec<u8>) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut request = [0_u8; 4096];
        let _ = stream.read(&mut request);
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(header.as_bytes()).expect("header");
        for byte in body {
            stream.write_all(&[byte]).expect("body");
            stream.flush().expect("flush");
            thread::sleep(Duration::from_millis(15));
        }
    });
    (port, handle)
}

fn serve_once(body: Vec<u8>) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut request = [0_u8; 4096];
        let _ = stream.read(&mut request);
        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(header.as_bytes()).expect("header");
        stream.write_all(&body).expect("body");
    });
    (port, handle)
}

#[test]
fn catalog_parses_and_validates() {
    let catalog = catalog().expect("catalog");
    assert_eq!(catalog.schema_version, core_models::CATALOG_SCHEMA_VERSION);
    let ids: Vec<&str> = catalog.packs.iter().map(|pack| pack.id.as_str()).collect();
    assert_eq!(ids, vec!["hinglish", "global", "silero-v6"]);
    for pack in &catalog.packs {
        assert!(pack.files[0].url.starts_with("https://"));
        assert_eq!(pack.files[0].sha256.len(), 64);
    }
    assert_eq!(
        catalog.default_pack().map(|pack| pack.id.as_str()),
        Some("hinglish")
    );
}

#[test]
fn known_model_file_names_match_the_engines() {
    assert_eq!(
        known_file_names("hinglish"),
        vec![core_stt::SttPack::hinglish().model_file]
    );
    assert_eq!(
        known_file_names("global"),
        vec![core_stt::SttPack::global(None).model_file]
    );
    assert_eq!(known_file_names("silero-v6"), vec!["silero_vad_v6.onnx"]);
    assert!(known_file_names("indic").is_empty());
}

#[test]
fn unknown_packs_use_the_url_file_name() {
    let pack = hello_pack(
        "https://example.com/some/model.bin?download=1".to_string(),
        HELLO_SHA256,
    );
    assert_eq!(file_target_name(&pack, &pack.files[0], 0), "model.bin");
}

#[test]
fn unsafe_url_names_fall_back_to_a_collision_free_name() {
    let mut pack = hello_pack("https://example.com/..".to_string(), HELLO_SHA256);
    assert_eq!(
        file_target_name(&pack, &pack.files[0], 0),
        "test-pack-0.bin"
    );
    pack.files.push(PackFile {
        url: "https://example.com/CON".to_string(),
        size: 5,
        sha256: HELLO_SHA256.to_string(),
    });
    assert_eq!(
        file_target_name(&pack, &pack.files[1], 1),
        "test-pack-1.bin"
    );
    let mut hostile = hello_pack("https://example.com/..".to_string(), HELLO_SHA256);
    hostile.id = "..".to_string();
    assert_eq!(
        file_target_name(&hostile, &hostile.files[0], 0),
        "pack-0.bin"
    );
}

#[test]
fn url_derived_file_names_are_one_safe_component() {
    let name_for = |url: &str| {
        let pack = hello_pack(url.to_string(), HELLO_SHA256);
        file_target_name(&pack, &pack.files[0], 0)
    };
    let backslash = '\\';

    assert_eq!(safe_file_name("model.bin"), Some("model.bin".to_string()));
    assert_eq!(
        safe_file_name("ggml-large-v3-turbo-q8_0.bin"),
        Some("ggml-large-v3-turbo-q8_0.bin".to_string())
    );
    let mut bad: Vec<String> = [
        "",
        ".",
        "..",
        "a/b",
        "C:",
        "CON",
        "con.bin",
        "PRN",
        "AUX",
        "NUL",
        "COM1",
        "LPT9",
        "name.",
        ".hidden",
        "name with space.bin",
        "quote\".bin",
        "nul\0.bin",
    ]
    .iter()
    .map(|value| (*value).to_string())
    .collect();
    bad.push(format!("a{backslash}b"));
    bad.push(format!("C:{backslash}evil.bin"));
    for bad in &bad {
        assert_eq!(safe_file_name(bad), None, "{bad:?} must be rejected");
    }
    let long = format!("{}.bin", "a".repeat(200));
    assert_eq!(safe_file_name(&long), None);

    let traversal = format!("https://example.com/..{backslash}..{backslash}evil");
    assert_eq!(name_for("https://example.com/.."), "test-pack-0.bin");
    assert_eq!(name_for("https://example.com/C:"), "test-pack-0.bin");
    assert_eq!(name_for("https://example.com/CON"), "test-pack-0.bin");
    assert_eq!(name_for("https://example.com/"), "test-pack-0.bin");
    assert_eq!(name_for(&traversal), "evil");
    assert_eq!(
        name_for(&format!("https://example.com/{long}")),
        "test-pack-0.bin"
    );

    for url in [
        "https://example.com/..".to_string(),
        traversal,
        "https://example.com/C:".to_string(),
        "https://example.com/CON".to_string(),
    ] {
        let name = name_for(&url);
        assert!(!name.contains(['/', '\\', ':']), "{url} produced {name}");
        assert_ne!(name, "..");
        assert_ne!(name, ".");
    }
}

#[test]
fn resolver_prefers_the_data_folder_then_dev_data_then_app_data() {
    let app = temp_dir("app");
    let data = temp_dir("data");
    let dev = temp_dir("dev");
    let dev_models = dev.join("models");
    std::fs::create_dir_all(&dev_models).expect("dev models");

    assert_eq!(resolve_models_dir(&app, None, None), app.join("models"));
    assert_eq!(resolve_models_dir(&app, None, Some(&dev)), dev_models);
    assert_eq!(
        resolve_models_dir(&app, Some(&data), Some(&dev)),
        data.join("models")
    );
    let missing_dev = app.join("does-not-exist");
    assert_eq!(
        resolve_models_dir(&app, None, Some(&missing_dev)),
        app.join("models")
    );
    let _ = std::fs::remove_dir_all(app);
    let _ = std::fs::remove_dir_all(data);
    let _ = std::fs::remove_dir_all(dev);
}

#[test]
fn installed_state_requires_the_exact_size() {
    let dir = temp_dir("installed");
    let pack = hello_pack("https://example.com/model.bin".to_string(), HELLO_SHA256);
    assert_eq!(pack_status(&dir, &pack, false).state, "missing");

    let destination = target_path(&dir, &pack, 0);
    std::fs::write(&destination, b"hel").expect("short");
    assert_eq!(pack_status(&dir, &pack, false).state, "missing");

    std::fs::write(&destination, b"hello").expect("hello");
    let status = pack_status(&dir, &pack, false);
    assert_eq!(status.state, "installed");
    assert_eq!(status.bytes, 5);
    assert_eq!(status.total_bytes, 5);
    assert_eq!(pack_status(&dir, &pack, true).state, "downloading");

    // The installed state is a size check. A same-size corrupt file still
    // reports installed, and only the hash check catches it.
    std::fs::write(&destination, b"world").expect("corrupt same size");
    assert_eq!(pack_status(&dir, &pack, false).state, "installed");
    assert_eq!(
        verify_pack_files(&dir, &pack).expect_err("hash").code,
        "pack_checksum"
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn verify_catches_a_corrupted_file_with_a_structured_code() {
    let dir = temp_dir("verify");
    let pack = hello_pack("https://example.com/model.bin".to_string(), HELLO_SHA256);
    let destination = target_path(&dir, &pack, 0);
    std::fs::write(&destination, b"hello").expect("hello");
    assert!(verify_pack_files(&dir, &pack).is_ok());
    std::fs::write(&destination, b"world").expect("world");
    assert_eq!(
        verify_pack_files(&dir, &pack).expect_err("wrong hash").code,
        "pack_checksum"
    );
    std::fs::write(&destination, b"hel").expect("short");
    assert_eq!(
        verify_pack_files(&dir, &pack).expect_err("wrong size").code,
        "pack_size"
    );
    std::fs::remove_file(&destination).expect("remove");
    assert_eq!(
        verify_pack_files(&dir, &pack).expect_err("missing").code,
        "pack_missing"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn downloads_a_pack_from_a_local_server() {
    let (port, server) = serve_once(b"hello".to_vec());
    let dir = temp_dir("download");
    let pack = hello_pack(format!("http://127.0.0.1:{port}/model.bin"), HELLO_SHA256);
    let mut events = Vec::new();
    download_pack_files(&dir, &pack, &AtomicBool::new(false), &mut |event| {
        events.push(event)
    })
    .expect("download");
    server.join().expect("server");
    assert_eq!(
        std::fs::read(target_path(&dir, &pack, 0)).expect("model"),
        b"hello"
    );
    assert!(events.iter().any(|event| event.stage == "downloading"));
    assert!(events.iter().any(|event| event.stage == "verifying"));
    assert_eq!(events.last().expect("last").stage, "installed");
    assert_eq!(events.last().expect("last").percent, 100);
    let sidecar = dir.join("model.bin.LICENSE.txt");
    let notice = std::fs::read_to_string(&sidecar).expect("licence sidecar");
    assert!(notice.contains("Licence: MIT"));
    assert!(notice.contains("Test licence text"));
    assert!(notice.contains("https://example.com/licence"));
    assert!(notice.contains("Test pack"));
    assert_eq!(pack_status(&dir, &pack, false).state, "installed");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_bad_checksum_leaves_no_model_file() {
    let (port, server) = serve_once(b"world".to_vec());
    let dir = temp_dir("mismatch");
    let pack = hello_pack(format!("http://127.0.0.1:{port}/model.bin"), HELLO_SHA256);
    let error = download_pack_files(&dir, &pack, &AtomicBool::new(false), &mut |_| {})
        .expect_err("checksum must fail");
    server.join().expect("server");
    assert_eq!(error.code, "pack_checksum");
    assert!(!target_path(&dir, &pack, 0).exists());
    assert!(!dir.join("model.bin.part").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn cancellation_removes_a_partial_download() {
    let dir = temp_dir("cancel");
    let pack = hello_pack("https://example.com/model.bin".to_string(), HELLO_SHA256);
    let cancel = AtomicBool::new(true);
    let error = download_pack_files(&dir, &pack, &cancel, &mut |_| {}).expect_err("cancelled");
    assert_eq!(error.code, "download_cancelled");
    assert!(!target_path(&dir, &pack, 0).exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn cancellation_at_the_hash_boundary_leaves_no_model_file() {
    let (port, server) = serve_once(b"hello".to_vec());
    let dir = temp_dir("cancel-hash");
    let pack = hello_pack(format!("http://127.0.0.1:{port}/model.bin"), HELLO_SHA256);
    let cancel = AtomicBool::new(false);
    let error = download_pack_files(&dir, &pack, &cancel, &mut |event| {
        if event.stage == "verifying" {
            cancel.store(true, Ordering::Relaxed);
        }
    })
    .expect_err("cancelled before hashing");
    server.join().expect("server");
    assert_eq!(error.code, "download_cancelled");
    assert!(events_never_installed(&dir, &pack));
    let _ = std::fs::remove_dir_all(dir);
}

fn events_never_installed(dir: &Path, pack: &PackManifest) -> bool {
    !target_path(dir, pack, 0).exists()
        && !dir.join("model.bin.part").exists()
        && !dir.join("model.bin.part.json").exists()
}

#[test]
fn deleting_a_pack_removes_model_and_partial_files() {
    let dir = temp_dir("delete");
    let pack = hello_pack("https://example.com/model.bin".to_string(), HELLO_SHA256);
    let destination = target_path(&dir, &pack, 0);
    std::fs::write(&destination, b"hello").expect("model");
    std::fs::write(dir.join("model.bin.part"), b"hel").expect("part");
    std::fs::write(dir.join("model.bin.part.json"), b"{}").expect("meta");
    std::fs::write(dir.join("model.bin.old"), b"old").expect("old");
    std::fs::write(dir.join("model.bin.LICENSE.txt"), b"notice").expect("notice");
    delete_pack_files(&dir, &pack).expect("delete");
    assert!(!destination.exists());
    assert!(!dir.join("model.bin.part").exists());
    assert!(!dir.join("model.bin.part.json").exists());
    assert!(!dir.join("model.bin.old").exists());
    assert!(!dir.join("model.bin.LICENSE.txt").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn cancelling_after_the_hash_prevents_install() {
    let dir = temp_dir("cancel-after-hash");
    let pack = hello_pack("https://example.com/model.bin".to_string(), HELLO_SHA256);
    let part = dir.join("model.bin.part");
    let destination = target_path(&dir, &pack, 0);
    let meta = dir.join("model.bin.part.json");
    std::fs::write(&part, b"hello").expect("part");
    let cancel = AtomicBool::new(false);
    let error = core_models::verify_and_install(
        &pack.files[0],
        &part,
        &destination,
        &meta,
        &cancel,
        &mut || cancel.store(true, Ordering::Relaxed),
    )
    .expect_err("cancelled after hashing");
    assert!(matches!(error, core_models::Error::Cancelled));
    assert!(!destination.exists());
    assert!(!part.exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_that_cannot_be_deleted_returns_a_structured_error() {
    let dir = temp_dir("delete-locked");
    let pack = hello_pack("https://example.com/model.bin".to_string(), HELLO_SHA256);
    let destination = target_path(&dir, &pack, 0);

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::write(&destination, b"hello").expect("model");
        let locked = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&destination)
            .expect("lock");
        let error = delete_pack_files(&dir, &pack).expect_err("locked file");
        assert_eq!(error.code, "pack_delete");
        assert!(destination.exists());
        drop(locked);
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(&destination, b"hello").expect("model");
        let mut permissions = std::fs::metadata(&dir).expect("metadata").permissions();
        permissions.set_mode(0o555);
        std::fs::set_permissions(&dir, permissions).expect("read-only folder");
        let error = delete_pack_files(&dir, &pack).expect_err("read-only folder");
        assert_eq!(error.code, "pack_delete");
        let mut permissions = std::fs::metadata(&dir).expect("metadata").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&dir, permissions).expect("writable folder");
    }

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn deleting_a_running_pack_cancels_the_worker_and_waits_before_removing_files() {
    let dir = temp_dir("delete-command");
    let state = ModelState::new(dir.clone(), catalog().expect("catalog"));
    let pack = state.catalog.find("hinglish").expect("hinglish").clone();
    let destination = target_path(&dir, &pack, 0);
    std::fs::write(&destination, b"partial").expect("model");
    let token = Arc::new(AtomicBool::new(false));
    state
        .downloads
        .lock()
        .expect("downloads")
        .insert("hinglish".to_string(), token.clone());
    let downloads = state.downloads.clone();
    let worker = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        downloads.lock().expect("downloads").remove("hinglish");
    });
    delete_pack_with_state(&state, "hinglish").expect("delete");
    worker.join().expect("worker");
    assert!(token.load(Ordering::Relaxed));
    assert_eq!(state.generation("hinglish"), 1);
    assert!(!destination.exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_delete_during_a_slow_download_cannot_be_undone_by_the_late_install() {
    let (port, server) = serve_slowly(b"hello".to_vec());
    let dir = temp_dir("delete-race");
    let pack = hello_pack(format!("http://127.0.0.1:{port}/model.bin"), HELLO_SHA256);
    let cancel = Arc::new(AtomicBool::new(false));
    let worker = {
        let dir = dir.clone();
        let pack = pack.clone();
        let cancel = cancel.clone();
        thread::spawn(move || download_pack_files(&dir, &pack, &cancel, &mut |_| {}))
    };
    for _ in 0..200 {
        if dir.join("model.bin.part").exists() {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    // Delete bumps the generation while the transfer is still running. The
    // worker finishes later and installs; the stale settle removes it again.
    let started = 0_u64;
    let current = started + 1;
    worker.join().expect("worker").expect("download");
    assert!(target_path(&dir, &pack, 0).exists(), "late install landed");
    let error = settle_download(&dir, &pack, started, current).expect_err("stale");
    server.join().expect("server");
    assert_eq!(error.code, "download_cancelled");
    assert!(!target_path(&dir, &pack, 0).exists());
    settle_download(&dir, &pack, started, started).expect("current generation");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn pack_bytes_saturates_instead_of_wrapping() {
    let mut pack = hello_pack("https://example.com/model.bin".to_string(), HELLO_SHA256);
    pack.files[0].size = u64::MAX;
    pack.files.push(PackFile {
        url: "https://example.com/second.bin".to_string(),
        size: 2,
        sha256: HELLO_SHA256.to_string(),
    });
    assert_eq!(pack_bytes(&pack), u64::MAX);
    assert_eq!(
        pack_status(&PathBuf::new(), &pack, false).total_bytes,
        u64::MAX
    );
}

#[test]
fn every_download_error_maps_to_a_stable_code() {
    use core_models::Error;
    let cases: Vec<(Error, &str)> = vec![
        (Error::Cancelled, "download_cancelled"),
        (
            Error::ChecksumMismatch {
                expected: "a".to_string(),
                actual: "b".to_string(),
            },
            "pack_checksum",
        ),
        (
            Error::SizeMismatch {
                expected: 1,
                actual: 2,
            },
            "pack_size",
        ),
        (
            Error::DiskFull {
                needed: 10,
                available: 1,
            },
            "disk_full",
        ),
        (
            Error::Io(std::io::Error::from(std::io::ErrorKind::StorageFull)),
            "disk_full",
        ),
        (Error::InvalidManifest("bad".to_string()), "pack_catalog"),
        (Error::InvalidUrl("bad".to_string()), "pack_catalog"),
        (Error::Http("offline".to_string()), "download_failed"),
        (
            Error::TooManyRetries {
                attempts: 3,
                last: "timeout".to_string(),
            },
            "download_failed",
        ),
        (Error::RangeRejected, "download_failed"),
    ];
    for (error, code) in cases {
        assert_eq!(download_error(error).code, code);
    }
}

const APEX_SHA256: &str = "bef6d9d571e9e7bd3cd2ebba8b2d5c9cc4731e210d6750ae6a9c621a87e60d4c";
const GLOBAL_SHA256: &str = "317eb69c11673c9de1e1f0d459b253999804ec71ac4c23c17ecf5fbe24e259a1";
const SILERO_SHA256: &str = "f6f4407b41e05e277e7f5cfd9b9ae957b1dfe763c6076a934734c0b448e09b31";

#[test]
fn catalog_pins_exact_sources_sizes_and_hashes() {
    let catalog = catalog().expect("catalog");
    let ids: Vec<&str> = catalog.packs.iter().map(|pack| pack.id.as_str()).collect();
    assert_eq!(ids, vec!["hinglish", "global", "silero-v6"]);

    let hinglish = catalog.find("hinglish").expect("hinglish");
    assert_eq!(hinglish.files.len(), 1);
    let apex = &hinglish.files[0];
    assert_eq!(apex.size, 874_188_075);
    assert_eq!(apex.sha256, APEX_SHA256);
    if apex.url.contains(PLACEHOLDER_REPO) {
        assert_eq!(
            apex.url,
            "https://huggingface.co/AUTHOR_HF_REPO/resolve/main/ggml-hinglish-apex-q8_0.bin"
        );
    } else {
        // A future author-hosted URL is allowed only when it serves this exact
        // file; the third-party Marquestra mirror is not the author's.
        assert!(apex.url.starts_with("https://huggingface.co/"));
        assert!(apex.url.ends_with("/ggml-hinglish-apex-q8_0.bin"));
        assert!(!apex.url.to_ascii_lowercase().contains("marquestra"));
    }
    assert!(hinglish.license.name.contains("Apache-2.0"));
    assert!(hinglish.attribution.contains("Oriserve"));

    let global = catalog.find("global").expect("global");
    assert_eq!(global.files.len(), 1);
    assert_eq!(
        global.files[0].url,
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q8_0.bin"
    );
    assert_eq!(global.files[0].size, 874_188_075);
    assert_eq!(global.files[0].sha256, GLOBAL_SHA256);

    let vad = catalog.find("silero-v6").expect("silero-v6");
    assert_eq!(vad.files.len(), 1);
    assert_eq!(
        vad.files[0].url,
        "https://raw.githubusercontent.com/snakers4/silero-vad/v6.3/src/silero_vad/data/silero_vad.onnx"
    );
    assert_eq!(vad.files[0].size, 2_204_103);
    assert_eq!(vad.files[0].sha256, SILERO_SHA256);

    for pack in &catalog.packs {
        for file in &pack.files {
            let url = &file.url;
            assert!(url.starts_with("https://"));
            assert!(
                url.starts_with("https://huggingface.co/")
                    || url.starts_with("https://raw.githubusercontent.com/"),
                "{url}"
            );
            assert_eq!(file.sha256.len(), 64);
            assert!(file.size > 0);
            assert!(url.ends_with(".bin") || url.ends_with(".onnx"), "{url}");
        }
    }
}

#[test]
fn only_the_apex_conversion_may_use_the_author_placeholder() {
    let catalog = catalog().expect("catalog");
    let placeholders = placeholder_urls(&catalog);
    assert!(placeholders.len() <= 1, "{placeholders:?}");
    for url in &placeholders {
        assert!(url.ends_with("ggml-hinglish-apex-q8_0.bin"), "{url}");
        assert!(catalog
            .find("hinglish")
            .is_some_and(|pack| pack.files.iter().any(|file| &file.url == url)));
    }
    if cfg!(debug_assertions) {
        // Development may still carry the Apex placeholder; it must never be
        // used for the publisher-served files.
        assert_eq!(placeholders.len(), 1);
    } else {
        // The release check that T7 wires up: no author placeholder ships.
        assert!(
            placeholders.is_empty(),
            "author placeholder URLs must not ship in a release build"
        );
    }
}

#[test]
#[ignore = "needs the private data folder with the real model files"]
fn data_folder_copies_match_the_catalog_hashes() {
    let models = data_dir(Path::new(env!("CARGO_MANIFEST_DIR"))).join("models");
    let catalog = catalog().expect("catalog");
    for pack in &catalog.packs {
        for (index, file) in pack.files.iter().enumerate() {
            let path = target_path(&models, pack, index);
            assert!(
                path.is_file(),
                "missing data-folder model {}",
                path.display()
            );
            assert_eq!(
                std::fs::metadata(&path).expect("metadata").len(),
                file.size,
                "size mismatch for {}",
                path.display()
            );
            let hash = core_models::sha256_file(&path).expect("hash");
            assert_eq!(hash.to_ascii_lowercase(), file.sha256.to_ascii_lowercase());
        }
    }
}

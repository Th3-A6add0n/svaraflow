//! Tests for the Tauri model catalog, model folder resolver and downloads.

use super::*;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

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
        &["ggml-hinglish-apex-q8_0.bin"]
    );
    assert_eq!(
        known_file_names("global"),
        &["ggml-large-v3-turbo-q8_0.bin"]
    );
    assert_eq!(known_file_names("silero-v6"), &["silero_vad_v6.onnx"]);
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
    assert_eq!(name_for("https://example.com/.."), "model.bin");
    assert_eq!(name_for("https://example.com/C:"), "model.bin");
    assert_eq!(name_for("https://example.com/CON"), "model.bin");
    assert_eq!(name_for("https://example.com/"), "model.bin");
    assert_eq!(name_for(&traversal), "evil");
    assert_eq!(
        name_for(&format!("https://example.com/{long}")),
        "model.bin"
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

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn verify_catches_a_corrupted_file() {
    let dir = temp_dir("verify");
    let pack = hello_pack("https://example.com/model.bin".to_string(), HELLO_SHA256);
    let destination = target_path(&dir, &pack, 0);
    std::fs::write(&destination, b"hello").expect("hello");
    assert!(verify_pack_files(&dir, &pack));
    std::fs::write(&destination, b"world").expect("world");
    assert!(!verify_pack_files(&dir, &pack));
    std::fs::remove_file(&destination).expect("remove");
    assert!(!verify_pack_files(&dir, &pack));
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
    assert_eq!(events.last().expect("last").stage, "verifying");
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
fn deleting_a_pack_removes_model_and_partial_files() {
    let dir = temp_dir("delete");
    let pack = hello_pack("https://example.com/model.bin".to_string(), HELLO_SHA256);
    let destination = target_path(&dir, &pack, 0);
    std::fs::write(&destination, b"hello").expect("model");
    std::fs::write(dir.join("model.bin.part"), b"hel").expect("part");
    std::fs::write(dir.join("model.bin.part.json"), b"{}").expect("meta");
    std::fs::write(dir.join("model.bin.LICENSE.txt"), b"notice").expect("notice");
    delete_pack_files(&dir, &pack);
    assert!(!destination.exists());
    assert!(!dir.join("model.bin.part").exists());
    assert!(!dir.join("model.bin.part.json").exists());
    assert!(!dir.join("model.bin.LICENSE.txt").exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_the_apex_conversion_may_use_the_author_placeholder() {
    let catalog = catalog().expect("catalog");
    let placeholders = placeholder_urls(&catalog);
    if cfg!(debug_assertions) {
        // Development may still carry the Apex placeholder; it must never be
        // used for the publisher-served files.
        for url in &placeholders {
            assert!(url.ends_with("ggml-hinglish-apex-q8_0.bin"), "{url}");
        }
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
    let models = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../svara-data/models");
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

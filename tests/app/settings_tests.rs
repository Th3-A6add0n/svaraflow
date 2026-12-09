//! Tests for the Tauri shell settings store, included through the
//! whitelisted hook in `app/src-tauri/src/settings.rs`.

use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "svaraflow-settings-{name}-{}-{unique}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn default_settings_round_trip() {
    let dir = temp_dir("round-trip");
    let path = dir.join("settings.json");
    let defaults = Settings::default();
    save(&path, &defaults).expect("save");
    let loaded = load(&path).expect("load");
    assert!(!loaded.recovered);
    assert_eq!(loaded.settings, defaults);
    assert!(loaded.path.ends_with("settings.json"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn missing_file_returns_defaults_without_writing() {
    let dir = temp_dir("missing");
    let path = dir.join("settings.json");
    let loaded = load(&path).expect("load");
    assert_eq!(loaded.settings, Settings::default());
    assert!(!loaded.recovered);
    assert!(!path.exists());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn version_zero_migrates_to_current() {
    let dir = temp_dir("v0");
    let path = dir.join("settings.json");
    fs::write(
        &path,
        r#"{"schemaVersion":0,"updateCheck":false,"firstRunComplete":true}"#,
    )
    .expect("write v0");
    let loaded = load(&path).expect("load");
    assert!(!loaded.recovered);
    assert_eq!(loaded.settings.schema_version, SETTINGS_SCHEMA_VERSION);
    assert!(!loaded.settings.update_check);
    assert!(loaded.settings.first_run_complete);
    assert_eq!(loaded.settings.compute.backend, ComputeBackend::Auto);
    assert!(loaded.settings.models.auto_download);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn newer_version_is_not_downgraded_or_deleted() {
    let dir = temp_dir("newer");
    let path = dir.join("settings.json");
    let original = r#"{"schemaVersion":99}"#;
    fs::write(&path, original).expect("write newer");
    let loaded = load(&path).expect("load");
    assert!(loaded.recovered);
    assert_eq!(loaded.settings, Settings::default());
    assert_eq!(fs::read_to_string(&path).expect("still there"), original);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn broken_json_is_moved_aside() {
    let dir = temp_dir("broken");
    let path = dir.join("settings.json");
    fs::write(&path, "{ this is not json").expect("write broken");
    let loaded = load(&path).expect("load");
    assert!(loaded.recovered);
    assert_eq!(loaded.settings, Settings::default());
    assert!(!path.exists());
    let names: Vec<String> = fs::read_dir(&dir)
        .expect("read dir")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .collect();
    assert_eq!(names.len(), 1);
    assert!(names[0].starts_with("settings.json.corrupt-"));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn unknown_fields_are_rejected_conservatively() {
    let dir = temp_dir("unknown");
    let path = dir.join("settings.json");
    fs::write(&path, r#"{"schemaVersion":1,"notARealSetting":true}"#).expect("write");
    let loaded = load(&path).expect("load");
    assert!(loaded.recovered);
    assert!(!path.exists());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn invalid_threads_are_rejected() {
    let mut settings = Settings::default();
    settings.compute.threads = Some(0);
    assert_eq!(validate(&settings).unwrap_err().code, "settings_threads");
    settings.compute.threads = Some(65);
    assert_eq!(validate(&settings).unwrap_err().code, "settings_threads");
    settings.compute.threads = Some(64);
    assert!(validate(&settings).is_ok());
    settings.compute.threads = Some(8);
    assert!(validate(&settings).is_ok());
}

#[test]
fn duplicate_selected_packs_are_rejected() {
    let mut settings = Settings::default();
    settings.models.selected_packs = vec!["hinglish".into(), "hinglish".into()];
    assert_eq!(validate(&settings).unwrap_err().code, "settings_pack");
}

#[test]
fn empty_selected_pack_is_rejected() {
    let mut settings = Settings::default();
    settings.models.selected_packs = vec!["  ".into()];
    assert_eq!(validate(&settings).unwrap_err().code, "settings_pack");
}

#[test]
fn reset_writes_defaults() {
    let dir = temp_dir("reset");
    let path = dir.join("settings.json");
    let mut changed = Settings {
        reduce_motion: true,
        ..Settings::default()
    };
    changed.compute.backend = ComputeBackend::Cpu;
    save(&path, &changed).expect("save");
    let defaults = reset(&path).expect("reset");
    assert_eq!(defaults, Settings::default());
    assert_eq!(load(&path).expect("load").settings, Settings::default());
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn speech_backend_maps_settings() {
    let mut settings = Settings::default();
    assert_eq!(speech_backend(&settings), core_stt::Backend::Auto);
    settings.compute.backend = ComputeBackend::Gpu;
    assert_eq!(speech_backend(&settings), core_stt::Backend::Gpu);
    settings.compute.backend = ComputeBackend::Cpu;
    assert_eq!(speech_backend(&settings), core_stt::Backend::Cpu);
}

#[test]
fn schema_version_mismatch_is_rejected_on_save() {
    let dir = temp_dir("version");
    let path = dir.join("settings.json");
    let settings = Settings {
        schema_version: 0,
        ..Settings::default()
    };
    assert_eq!(save(&path, &settings).unwrap_err().code, "settings_version");
    let _ = fs::remove_dir_all(dir);
}

#[cfg(unix)]
#[test]
fn unix_settings_keep_owner_only_mode_after_first_write_and_overwrite() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("mode");
    let path = dir.join("settings.json");
    let settings = Settings::default();
    save(&path, &settings).expect("first write");
    let first = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
    assert_eq!(first, 0o600);
    save(&path, &settings).expect("overwrite");
    let second = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
    assert_eq!(second, 0o600);
    let _ = fs::remove_dir_all(dir);
}

//! Tests for user preset validation, storage and export.

use super::*;

use std::time::{SystemTime, UNIX_EPOCH};

use core_captions::CaptionStyle;
use serde_json::json;

fn temp_dir(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "svaraflow-presets-{name}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn silence_bundle() -> Value {
    json!({
        "kind": "silence",
        "schemaVersion": 1,
        "defaultId": "jumpy",
        "presets": [
            {
                "id": "jumpy",
                "name": "Jumpy",
                "builtin": true,
                "schemaVersion": 1,
                "value": {
                    "removeLongerThanMs": 50,
                    "keepTalksLongerThanMs": 100,
                    "marginBeforeMs": 60,
                    "marginAfterMs": 80
                }
            }
        ]
    })
}

fn caption_bundle() -> Value {
    let style = serde_json::to_value(CaptionStyle::default()).expect("style");
    json!({
        "kind": "captions",
        "schemaVersion": 1,
        "presets": [
            {
                "id": "mine",
                "name": "Mine",
                "builtin": false,
                "schemaVersion": 1,
                "value": style
            }
        ]
    })
}

#[test]
fn empty_bundles_are_allowed_and_normalised() {
    let value = json!({"kind": "silence", "schemaVersion": 1, "presets": []});
    let normalised = validate_bundle(PresetKind::Silence, &value).expect("empty");
    assert_eq!(normalised["kind"], "silence");
    assert_eq!(normalised["presets"].as_array().expect("array").len(), 0);
    assert_eq!(
        validate_bundle(
            PresetKind::Silence,
            &json!({"kind": "silence", "schemaVersion": 1, "defaultId": "x", "presets": []})
        )
        .expect_err("default")
        .code,
        "preset_invalid"
    );
}

#[test]
fn rejects_a_wrong_kind_version_or_missing_array() {
    assert_eq!(
        validate_bundle(PresetKind::Silence, &caption_bundle())
            .expect_err("kind")
            .code,
        "preset_invalid"
    );
    assert_eq!(
        validate_bundle(
            PresetKind::Silence,
            &json!({"kind": "silence", "schemaVersion": 2, "presets": []})
        )
        .expect_err("version")
        .code,
        "preset_version"
    );
    assert_eq!(
        validate_bundle(
            PresetKind::Silence,
            &json!({"kind": "silence", "schemaVersion": 1})
        )
        .expect_err("array")
        .code,
        "preset_invalid"
    );
}

#[test]
fn validates_silence_and_caption_values() {
    let silence = validate_bundle(PresetKind::Silence, &silence_bundle()).expect("silence");
    assert_eq!(silence["presets"][0]["id"], "jumpy");
    assert_eq!(silence["presets"][0]["value"]["removeLongerThanMs"], 50);

    let captions = validate_bundle(PresetKind::Captions, &caption_bundle()).expect("captions");
    assert_eq!(captions["presets"][0]["id"], "mine");

    let mut bad = caption_bundle();
    bad["presets"][0]["value"]["layout"]["fontSizePx"] = json!(0);
    assert_eq!(
        validate_bundle(PresetKind::Captions, &bad)
            .expect_err("bad style")
            .code,
        "preset_invalid"
    );
}

#[test]
fn writes_and_reads_a_user_bundle() {
    let dir = temp_dir("round-trip");
    let value = validate_bundle(PresetKind::Captions, &caption_bundle()).expect("bundle");
    let bytes = serde_json::to_vec_pretty(&value).expect("bytes");
    let path = bundle_path(&dir, PresetKind::Captions);
    write_atomic(&path, &bytes).expect("write");
    let text = std::fs::read_to_string(&path).expect("read");
    let loaded: Value = serde_json::from_str(&text).expect("json");
    assert_eq!(loaded["kind"], "captions");
    assert_eq!(loaded["presets"].as_array().expect("array").len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn export_is_pretty_and_revalidates() {
    let text = preset_export("silence".to_string(), silence_bundle()).expect("export");
    assert!(text.contains("\n  \"kind\": \"silence\""));
    assert_eq!(
        preset_import("silence".to_string(), text)
            .expect("import")
            .get("presets")
            .and_then(Value::as_array)
            .expect("presets")
            .len(),
        1
    );
    assert_eq!(
        preset_import("captions".to_string(), "{ not json".to_string())
            .expect_err("json")
            .code,
        "preset_invalid"
    );
    assert_eq!(
        preset_import("unknown".to_string(), "{}".to_string())
            .expect_err("kind")
            .code,
        "preset_kind"
    );
}

#[cfg(unix)]
#[test]
fn unix_preset_bundles_keep_owner_only_mode_after_first_write_and_overwrite() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("mode");
    let path = bundle_path(&dir, PresetKind::Silence);
    write_atomic(&path, b"{}").expect("first write");
    let first = std::fs::metadata(&path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(first, 0o600);
    write_atomic(&path, b"{}").expect("overwrite");
    let second = std::fs::metadata(&path)
        .expect("metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(second, 0o600);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn load_and_save_helpers_round_trip_the_user_bundle() {
    let dir = temp_dir("wrapper");
    let bundle = silence_bundle();
    let saved = save_user(&dir, PresetKind::Silence, bundle.clone()).expect("save");
    let loaded = load_user(&dir, PresetKind::Silence).expect("load");
    assert_eq!(loaded, saved);
    let empty = load_user(&dir, PresetKind::Captions).expect("empty");
    assert_eq!(empty["presets"].as_array().map(Vec::len), Some(0));
    let _ = std::fs::remove_dir_all(dir);
}

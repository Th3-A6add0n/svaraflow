//! Pack manifest parsing and validation tests.

use core_models::{ManifestError, PackCatalog, PackKind, CATALOG_SCHEMA_VERSION};

const SAMPLE: &str = include_str!("../../fixtures/models/sample-packs.json");

fn sample() -> serde_json::Value {
    serde_json::from_str(SAMPLE).expect("sample JSON parses")
}

fn parse(value: &serde_json::Value) -> Result<PackCatalog, String> {
    PackCatalog::from_json(&value.to_string()).map_err(|error| error.to_string())
}

fn assert_invalid(value: &serde_json::Value, needle: &str) {
    let error = parse(value).expect_err("manifest should be rejected");
    assert!(
        error.contains(needle),
        "error {error:?} does not mention {needle:?}"
    );
}

#[test]
fn loads_the_sample_catalog() {
    let catalog = PackCatalog::from_json(SAMPLE).expect("sample catalog");
    assert_eq!(catalog.schema_version, CATALOG_SCHEMA_VERSION);
    assert_eq!(catalog.packs.len(), 2);
    assert_eq!(catalog.total_bytes(), 1_748_000_000);

    let hinglish = catalog.find("hinglish").expect("hinglish pack");
    assert_eq!(hinglish.kind, PackKind::Speech);
    assert!(hinglish.is_default);
    assert_eq!(hinglish.languages, vec!["hinglish"]);

    assert_eq!(
        catalog.default_pack().map(|pack| pack.id.as_str()),
        Some("hinglish")
    );
    assert_eq!(catalog.find("global").expect("global pack").files.len(), 1);
    assert!(catalog.find("missing").is_none());
}

#[test]
fn round_trips_through_json() {
    let catalog = PackCatalog::from_json(SAMPLE).expect("sample catalog");
    let text = serde_json::to_string(&catalog).expect("serialize");
    let again = PackCatalog::from_json(&text).expect("re-parse");
    assert_eq!(catalog, again);
}

#[test]
fn rejects_an_empty_name() {
    let mut value = sample();
    value["packs"][0]["name"] = serde_json::json!("  ");
    assert_invalid(&value, "name");
}

#[test]
fn total_bytes_saturates_on_hostile_sizes() {
    let mut value = sample();
    value["packs"][0]["files"][0]["size"] = serde_json::json!(u64::MAX);
    value["packs"][1]["files"][0]["size"] = serde_json::json!(u64::MAX);
    let catalog = parse(&value).expect("individually valid sizes");
    assert_eq!(catalog.total_bytes(), u64::MAX);
}

#[test]
fn rejects_an_empty_catalog() {
    let mut value = sample();
    value["packs"] = serde_json::json!([]);
    assert_invalid(&value, "at least one pack");
}

#[test]
fn rejects_a_wrong_schema_version() {
    let mut value = sample();
    value["schemaVersion"] = serde_json::json!(99);
    assert_invalid(&value, "schema version");
}

#[test]
fn rejects_duplicate_ids() {
    let mut value = sample();
    let clone = value["packs"][0].clone();
    value["packs"].as_array_mut().expect("array").push(clone);
    assert_invalid(&value, "duplicate pack id");
}

#[test]
fn rejects_more_than_one_default() {
    let mut value = sample();
    value["packs"][1]["default"] = serde_json::json!(true);
    assert_invalid(&value, "at most one pack");
}

#[test]
fn rejects_invalid_ids() {
    for id in ["", "Hinglish", "with space", "-leading", "trailing-"] {
        let mut value = sample();
        value["packs"][0]["id"] = serde_json::json!(id);
        assert_invalid(&value, "pack id");
    }
}

#[test]
fn rejects_invalid_urls() {
    for url in [
        "",
        "ftp://example.com/file",
        "https://",
        "https:///file",
        "file:///x",
    ] {
        let mut value = sample();
        value["packs"][0]["files"][0]["url"] = serde_json::json!(url);
        assert_invalid(&value, "URL");
    }
}

#[test]
fn rejects_bad_hashes() {
    for hash in ["", "abc", &"g".repeat(64), &"a".repeat(63), &"a".repeat(65)] {
        let mut value = sample();
        value["packs"][0]["files"][0]["sha256"] = serde_json::json!(hash);
        assert_invalid(&value, "sha256");
    }
}

#[test]
fn accepts_uppercase_hashes() {
    let mut value = sample();
    value["packs"][0]["files"][0]["sha256"] = serde_json::json!("A".repeat(64));
    parse(&value).expect("uppercase hex is valid");
}

#[test]
fn rejects_zero_sizes() {
    let mut value = sample();
    value["packs"][0]["files"][0]["size"] = serde_json::json!(0);
    assert_invalid(&value, "size");
}

#[test]
fn rejects_a_pack_without_files() {
    let mut value = sample();
    value["packs"][0]["files"] = serde_json::json!([]);
    assert_invalid(&value, "at least one file");
}

#[test]
fn rejects_empty_licence_and_attribution() {
    let mut value = sample();
    value["packs"][0]["license"]["name"] = serde_json::json!("");
    assert_invalid(&value, "licence");

    let mut value = sample();
    value["packs"][0]["license"]["text"] = serde_json::json!(" ");
    assert_invalid(&value, "licence");

    let mut value = sample();
    value["packs"][0]["attribution"] = serde_json::json!("");
    assert_invalid(&value, "attribution");

    let mut value = sample();
    value["packs"][0]["license"]["url"] = serde_json::json!("ftp://example.com/licence");
    assert_invalid(&value, "licence URL");
}

#[test]
fn rejects_empty_languages() {
    let mut value = sample();
    value["packs"][0]["languages"] = serde_json::json!([]);
    assert_invalid(&value, "language");

    let mut value = sample();
    value["packs"][0]["languages"] = serde_json::json!([""]);
    assert_invalid(&value, "language");
}

#[test]
fn rejects_zero_hardware() {
    let mut value = sample();
    value["packs"][0]["minimumHardware"]["ramMb"] = serde_json::json!(0);
    assert_invalid(&value, "RAM");

    let mut value = sample();
    value["packs"][0]["minimumHardware"]["diskMb"] = serde_json::json!(0);
    assert_invalid(&value, "disk");

    let mut value = sample();
    value["packs"][0]["minimumHardware"]["vramMb"] = serde_json::json!(0);
    assert_invalid(&value, "VRAM");
}

#[test]
fn rejects_unknown_fields_and_bad_enums() {
    let mut value = sample();
    value["packs"][0]["surprise"] = serde_json::json!(true);
    assert!(parse(&value).is_err());

    let mut value = sample();
    value["packs"][0]["kind"] = serde_json::json!("hologram");
    assert!(parse(&value).is_err());

    let mut value = sample();
    value["packs"][0]["engine"] = serde_json::json!("magic");
    assert!(parse(&value).is_err());
}

#[test]
fn accepts_a_valid_manual_manifest() {
    let catalog = PackCatalog::from_json(
        r#"{
            "schemaVersion": 1,
            "packs": [{
                "id": "vad",
                "name": "Voice activity",
                "kind": "vad",
                "engine": "onnx_runtime",
                "files": [{
                    "url": "https://example.com/vad.onnx",
                    "size": 2,
                    "sha256": "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"
                }],
                "license": {"name": "MIT", "text": "MIT licence text."},
                "attribution": "Test fixture.",
                "languages": ["any"],
                "minimumHardware": {"ramMb": 512, "diskMb": 8}
            }]
        }"#,
    )
    .expect("valid manifest");
    assert_eq!(catalog.packs[0].kind, PackKind::Vad);
    assert!(!catalog.packs[0].is_default);
}

#[test]
fn manifest_error_is_displayed() {
    let error = ManifestError("boom".to_string());
    assert_eq!(error.to_string(), "boom");
}

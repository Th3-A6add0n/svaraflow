//! Generic preset codec, migration and bundle tests.

use core_presets::{Error, Preset, PresetCodec};
use proptest::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Demo {
    label: String,
    value: u32,
}

const V0: &str = include_str!("../../fixtures/presets/v0-demo.json");

fn migrate_0(value: Value) -> core_presets::Result<Value> {
    let mut object = value
        .as_object()
        .cloned()
        .ok_or_else(|| Error::InvalidPreset("v0 value is not an object".to_string()))?;
    let amount = object
        .remove("amount")
        .and_then(|value| value.as_u64())
        .ok_or_else(|| Error::InvalidPreset("v0 value has no amount".to_string()))?;
    let label = object
        .remove("label")
        .and_then(|value| value.as_str().map(str::to_owned))
        .ok_or_else(|| Error::InvalidPreset("v0 value has no label".to_string()))?;
    Ok(json!({ "label": format!("{label}-migrated"), "value": amount * 2 }))
}

fn failing_migration(_value: Value) -> core_presets::Result<Value> {
    Err(Error::InvalidPreset("migration refuses".to_string()))
}

fn migrate_1(value: Value) -> core_presets::Result<Value> {
    let object = value
        .as_object()
        .ok_or_else(|| Error::InvalidPreset("v1 value is not an object".to_string()))?;
    let label = object
        .get("label")
        .and_then(|value| value.as_str())
        .ok_or_else(|| Error::InvalidPreset("v1 value has no label".to_string()))?;
    let amount = object
        .get("value")
        .and_then(|value| value.as_u64())
        .ok_or_else(|| Error::InvalidPreset("v1 value has no value".to_string()))?;
    Ok(json!({ "label": format!("{label}-v2"), "value": amount + 1 }))
}

fn validate_demo(value: &Demo) -> core_presets::Result<()> {
    if value.value == 0 {
        return Err(Error::InvalidPreset("value must be positive".to_string()));
    }
    Ok(())
}

fn codec() -> PresetCodec<Demo> {
    PresetCodec::new("demo", 1, vec![migrate_0], validate_demo).expect("codec")
}

fn demo_preset() -> Preset<Demo> {
    Preset {
        id: "sample".to_string(),
        name: "Sample".to_string(),
        builtin: false,
        value: Demo {
            label: "hello".to_string(),
            value: 7,
        },
        schema_version: 1,
    }
}

#[test]
fn imports_and_migrates_a_version_zero_file() {
    let preset = codec().import(V0).expect("import v0");
    assert_eq!(
        preset.value,
        Demo {
            label: "old-migrated".to_string(),
            value: 10
        }
    );
    assert_eq!(preset.schema_version, 1);
    assert_eq!(preset.id, "legacy");
    assert_eq!(preset.name, "Legacy");
    assert!(!preset.builtin);
}

#[test]
fn a_current_version_import_does_not_migrate_again() {
    let first = codec().import(V0).expect("first import");
    let exported = codec().export(&first).expect("export");
    let second = codec().import(&exported).expect("second import");
    assert_eq!(first, second);
    assert_eq!(second.value.label, "old-migrated");
}

#[test]
fn a_second_migration_step_runs_in_order() {
    let codec: PresetCodec<Demo> =
        PresetCodec::new("demo", 2, vec![migrate_0, migrate_1], validate_demo).expect("codec");
    let preset = codec.import(V0).expect("import v0 through two steps");
    assert_eq!(preset.schema_version, 2);
    assert_eq!(
        preset.value,
        Demo {
            label: "old-migrated-v2".to_string(),
            value: 11
        }
    );
    let exported = codec.export(&preset).expect("export");
    let again = codec.import(&exported).expect("re-import");
    assert_eq!(preset, again);
}

#[test]
fn exports_and_imports_one_preset() {
    let preset = demo_preset();
    let text = codec().export(&preset).expect("export");
    let parsed = codec().import(&text).expect("import");
    assert_eq!(preset, parsed);
}

#[test]
fn bundled_export_and_import_are_inverse() {
    let mut second = demo_preset();
    second.id = "other".to_string();
    second.name = "Other".to_string();
    second.value.value = 9;
    let text = codec()
        .export_bundle(&[demo_preset(), second.clone()], Some("other"))
        .expect("export bundle");
    let bundle = codec().import_bundle(&text).expect("import bundle");
    assert_eq!(bundle.kind, "demo");
    assert_eq!(bundle.schema_version, 1);
    assert_eq!(bundle.default_id.as_deref(), Some("other"));
    assert_eq!(bundle.presets, vec![demo_preset(), second]);
}

#[test]
fn bundle_with_migrated_presets_works() {
    let legacy = codec().import(V0).expect("legacy");
    let text = codec()
        .export_bundle(std::slice::from_ref(&legacy), None)
        .expect("bundle");
    let bundle = codec().import_bundle(&text).expect("import");
    assert_eq!(bundle.presets, vec![legacy]);
}

#[test]
fn rejects_malformed_json() {
    assert!(matches!(codec().import("not json"), Err(Error::Json(_))));
}

#[test]
fn rejects_a_newer_schema_version() {
    let mut value: Value = serde_json::from_str(V0).expect("v0 json");
    value["schemaVersion"] = json!(5);
    assert!(matches!(
        codec().import(&value.to_string()),
        Err(Error::UnsupportedVersion {
            found: 5,
            supported: 1
        })
    ));
}

#[test]
fn rejects_invalid_metadata() {
    let mut text: Value = serde_json::from_str(V0).expect("v0 json");
    text["id"] = json!("Bad Id");
    assert!(matches!(
        codec().import(&text.to_string()),
        Err(Error::InvalidPreset(_))
    ));

    let mut text: Value = serde_json::from_str(V0).expect("v0 json");
    text["name"] = json!("   ");
    assert!(matches!(
        codec().import(&text.to_string()),
        Err(Error::InvalidPreset(_))
    ));
}

#[test]
fn rejects_a_value_that_fails_validation() {
    let mut text: Value = serde_json::from_str(V0).expect("v0 json");
    text["value"]["amount"] = json!(0);
    assert!(matches!(
        codec().import(&text.to_string()),
        Err(Error::InvalidPreset(_))
    ));
}

#[test]
fn reports_a_migration_failure() {
    let failing: PresetCodec<Demo> =
        PresetCodec::new("demo", 1, vec![failing_migration], validate_demo).expect("codec");
    assert!(matches!(
        failing.import(V0),
        Err(Error::Migration { from: 0, .. })
    ));
}

#[test]
fn rejects_a_bad_codec_configuration() {
    assert!(matches!(
        PresetCodec::<Demo>::new("demo", 1, vec![migrate_0, migrate_0], validate_demo),
        Err(Error::InvalidCodec(_))
    ));
    assert!(matches!(
        PresetCodec::<Demo>::new("Bad", 0, vec![], validate_demo),
        Err(Error::InvalidCodec(_))
    ));
}

#[test]
fn rejects_bundles_without_presets_or_with_duplicates() {
    let codec = codec();
    assert!(codec.export_bundle(&[], None).is_err());

    let text = codec
        .export_bundle(&[demo_preset(), demo_preset()], None)
        .expect_err("duplicates");
    assert!(text.to_string().contains("duplicate"));

    let bundle = json!({
        "kind": "demo",
        "schemaVersion": 1,
        "presets": [
            { "id": "same", "name": "A", "builtin": false, "schemaVersion": 1, "value": {"label":"a","value":1} },
            { "id": "same", "name": "B", "builtin": false, "schemaVersion": 1, "value": {"label":"b","value":2} }
        ]
    });
    assert!(codec.import_bundle(&bundle.to_string()).is_err());
}

#[test]
fn rejects_a_default_that_is_not_in_the_bundle() {
    assert!(codec()
        .export_bundle(&[demo_preset()], Some("missing"))
        .is_err());

    let bundle = json!({
        "kind": "demo",
        "schemaVersion": 1,
        "defaultId": "missing",
        "presets": [
            { "id": "one", "name": "A", "builtin": false, "schemaVersion": 1, "value": {"label":"a","value":1} }
        ]
    });
    assert!(codec().import_bundle(&bundle.to_string()).is_err());
}

#[test]
fn rejects_a_bundle_of_another_kind() {
    let bundle = json!({
        "kind": "other",
        "schemaVersion": 1,
        "presets": [
            { "id": "one", "name": "A", "builtin": false, "schemaVersion": 1, "value": {"label":"a","value":1} }
        ]
    });
    assert!(codec().import_bundle(&bundle.to_string()).is_err());
}

#[test]
fn rejects_a_bundle_at_another_document_version() {
    let codec = codec();
    let text = codec.export_bundle(&[demo_preset()], None).expect("bundle");
    let mut value: Value = serde_json::from_str(&text).expect("json");
    value["schemaVersion"] = json!(0);
    assert!(matches!(
        codec.import_bundle(&value.to_string()),
        Err(Error::UnsupportedVersion {
            found: 0,
            supported: 1
        })
    ));
}

#[test]
fn rejects_an_export_at_the_wrong_version() {
    let mut preset = demo_preset();
    preset.schema_version = 0;
    assert!(codec().export(&preset).is_err());
}

proptest! {
    #[test]
    fn bundle_round_trip(
        amount in 1u32..100_000,
        label in "[a-z]{1,12}",
    ) {
        let codec = codec();
        let preset = Preset {
            id: "sample".to_string(),
            name: "Sample".to_string(),
            builtin: true,
            value: Demo { label, value: amount },
            schema_version: 1,
        };
        let text = codec.export_bundle(std::slice::from_ref(&preset), Some("sample")).expect("export");
        let bundle = codec.import_bundle(&text).expect("import");
        prop_assert_eq!(bundle.presets, vec![preset]);
        prop_assert_eq!(bundle.default_id.as_deref(), Some("sample"));
    }
}

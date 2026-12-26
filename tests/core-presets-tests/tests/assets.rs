//! Shipped preset asset tests: silence timings, caption styles and contrast.

use core_audio::{SilenceSettings, SilenceTiming};
use core_captions::{CaptionBox, CaptionStyle};
use core_presets::{Preset, PresetCodec};

const SILENCE: &str = include_str!("../../../assets/presets/silence.json");
const CAPTIONS: &str = include_str!("../../../assets/presets/captions.json");

fn silence_codec() -> PresetCodec<SilenceTiming> {
    PresetCodec::new("silence", 1, Vec::new(), |_: &SilenceTiming| Ok(())).expect("silence codec")
}

fn captions_codec() -> PresetCodec<CaptionStyle> {
    PresetCodec::new("captions", 1, Vec::new(), |style: &CaptionStyle| {
        style
            .validate()
            .map_err(|error| core_presets::Error::InvalidPreset(error.to_string()))
    })
    .expect("captions codec")
}

#[test]
fn caption_box_defaults_and_invalid_ranges_are_checked() {
    let default = CaptionBox::default();
    assert!(!default.enabled);
    assert_eq!(default.color_hex, "#000000");
    assert_eq!(default.opacity_pct, 70.0);

    let mut style = CaptionStyle::default();
    style.layout.font_size_px = 0.0;
    assert!(style.validate().is_err());
    style = CaptionStyle::default();
    style.layout.font_size_px = 501.0;
    assert!(style.validate().is_err());
    style = CaptionStyle::default();
    style.layout.lines = 3;
    assert!(style.validate().is_err());
    style = CaptionStyle::default();
    style.layout.max_width_pct = 101.0;
    assert!(style.validate().is_err());
    style = CaptionStyle::default();
    style.layout.y_pct = -1.0;
    assert!(style.validate().is_err());
    style = CaptionStyle::default();
    style.outline.thickness_px = -1.0;
    assert!(style.validate().is_err());
    style = CaptionStyle::default();
    style.box_style.opacity_pct = 101.0;
    assert!(style.validate().is_err());
    style = CaptionStyle::default();
    style.font.family = "  ".to_string();
    assert!(style.validate().is_err());
}

#[test]
fn the_shipped_silence_presets_load() {
    let bundle = silence_codec()
        .import_bundle(SILENCE)
        .expect("silence bundle");
    assert_eq!(bundle.kind, "silence");
    assert_eq!(bundle.schema_version, 1);
    assert_eq!(bundle.default_id.as_deref(), Some("jumpy"));
    assert_eq!(bundle.presets.len(), 5);

    let expected = [
        ("calm", "Calm", 500),
        ("measured", "Measured", 350),
        ("paced", "Paced", 200),
        ("energetic", "Energetic", 100),
        ("jumpy", "Jumpy", 50),
    ];
    assert_eq!(bundle.presets.len(), expected.len());
    for (preset, (id, name, value)) in bundle.presets.iter().zip(expected) {
        assert_eq!(preset.id, id);
        assert_eq!(preset.name, name);
        assert_eq!(preset.value.remove_longer_than_ms, value);
        assert_eq!(preset.value.keep_talks_longer_than_ms, value);
        assert_eq!(preset.value.margin_before_ms, value);
        assert_eq!(preset.value.margin_after_ms, value);
        assert!(preset.builtin);
        assert_eq!(preset.schema_version, 1);
    }
    assert_eq!(
        bundle.default_preset().map(|preset| preset.name.as_str()),
        Some("Jumpy")
    );
}

#[test]
fn core_silence_defaults_equal_the_default_preset() {
    let bundle = silence_codec()
        .import_bundle(SILENCE)
        .expect("silence bundle");
    let preset = bundle.default_preset().expect("default preset");
    let settings = SilenceSettings::default();
    assert_eq!(
        settings.remove_longer_than_ms,
        preset.value.remove_longer_than_ms
    );
    assert_eq!(
        settings.keep_talks_longer_than_ms,
        preset.value.keep_talks_longer_than_ms
    );
    assert_eq!(settings.margin_before_ms, preset.value.margin_before_ms);
    assert_eq!(settings.margin_after_ms, preset.value.margin_after_ms);
    assert_eq!(
        (
            settings.remove_longer_than_ms,
            settings.keep_talks_longer_than_ms,
            settings.margin_before_ms,
            settings.margin_after_ms
        ),
        (50, 50, 50, 50)
    );
    assert!(settings.auto);
    assert_eq!(settings.mode, core_audio::SilenceMode::Remove);
}

#[test]
fn silence_timings_apply_without_touching_the_threshold() {
    let bundle = silence_codec()
        .import_bundle(SILENCE)
        .expect("silence bundle");
    let mut settings = SilenceSettings {
        threshold_db: -33.0,
        auto: false,
        ..SilenceSettings::default()
    };
    bundle.presets[0].value.apply_to(&mut settings);
    assert_eq!(settings.threshold_db, -33.0);
    assert!(!settings.auto);
    assert_eq!(settings.remove_longer_than_ms, 500);
    assert_eq!(settings.keep_talks_longer_than_ms, 500);
    assert_eq!(settings.margin_before_ms, 500);
    assert_eq!(settings.margin_after_ms, 500);
}

#[test]
fn the_shipped_caption_presets_load() {
    let bundle = captions_codec()
        .import_bundle(CAPTIONS)
        .expect("caption bundle");
    assert_eq!(bundle.kind, "captions");
    assert_eq!(bundle.schema_version, 1);
    assert_eq!(bundle.default_id.as_deref(), Some("clean"));
    assert_eq!(bundle.presets.len(), 6);
    let ids: Vec<&str> = bundle
        .presets
        .iter()
        .map(|preset| preset.id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["clean", "bold", "karaoke", "outline", "boxed", "minimal"]
    );
    let names: Vec<&str> = bundle
        .presets
        .iter()
        .map(|preset| preset.name.as_str())
        .collect();
    assert_eq!(
        names,
        vec!["Clean", "Bold", "Karaoke", "Outline", "Boxed", "Minimal"]
    );
    for preset in &bundle.presets {
        preset.value.validate().expect("style validates");
        assert!(preset.builtin);
        assert_eq!(preset.schema_version, 1);
    }
}

#[test]
fn caption_presets_keep_a_readable_contrast() {
    let bundle = captions_codec()
        .import_bundle(CAPTIONS)
        .expect("caption bundle");
    for preset in &bundle.presets {
        let style = &preset.value;
        let mut checked = false;
        if style.outline.enabled {
            let ratio = contrast(
                parse_hex(&style.font.color_hex),
                parse_hex(&style.outline.color_hex),
            );
            assert!(
                ratio >= 4.5,
                "preset {}: text/outline contrast is {ratio:.2}",
                preset.id
            );
            checked = true;
        }
        if style.box_style.enabled {
            let ratio = box_contrast(&style.font.color_hex, &style.box_style);
            assert!(
                ratio >= 4.5,
                "preset {}: text/box contrast is {ratio:.2}",
                preset.id
            );
            checked = true;
        }
        if style.animation.enabled && style.animation.box_style.enabled {
            let ratio = box_contrast(&style.font.color_hex, &style.animation.box_style);
            assert!(
                ratio >= 4.5,
                "preset {}: text/animation-box contrast is {ratio:.2}",
                preset.id
            );
            checked = true;
        }
        assert!(
            checked,
            "preset {} has neither an outline nor a box",
            preset.id
        );
    }
}

#[test]
fn caption_preset_ids_are_unique_and_default_exists() {
    let bundle = captions_codec()
        .import_bundle(CAPTIONS)
        .expect("caption bundle");
    let mut ids = std::collections::HashSet::new();
    for preset in &bundle.presets {
        assert!(ids.insert(preset.id.as_str()));
    }
    assert!(ids.contains(bundle.default_id.as_deref().expect("default")));
}

#[test]
fn a_hand_made_caption_preset_round_trips() {
    let mut style = CaptionStyle::default();
    style.layout.font_size_px = 48.0;
    style.outline.color_hex = "#101820".to_string();
    let preset = Preset {
        id: "custom".to_string(),
        name: "Custom".to_string(),
        builtin: false,
        value: style,
        schema_version: 1,
    };
    let codec = captions_codec();
    let text = codec.export(&preset).expect("export");
    let parsed = codec.import(&text).expect("import");
    assert_eq!(preset, parsed);
}

#[test]
fn an_invalid_caption_style_is_rejected() {
    let mut style = CaptionStyle::default();
    style.font.color_hex = "white".to_string();
    let preset = Preset {
        id: "bad".to_string(),
        name: "Bad".to_string(),
        builtin: false,
        value: style,
        schema_version: 1,
    };
    assert!(captions_codec().export(&preset).is_err());
}

#[test]
fn default_caption_style_matches_the_dark_theme_defaults() {
    let style = CaptionStyle::default();
    style.validate().expect("default style is valid");
    assert_eq!(style.font.family, "Poppins");
    assert_eq!(style.font.color_hex, "#FFFFFF");
    assert_eq!(style.animation.highlight.color_hex, "#FF6EB4");
    assert!(style.outline.enabled);
    assert!(!style.box_style.enabled);
    assert_eq!(style.layout.lines, 2);
}

fn parse_hex(value: &str) -> [f64; 3] {
    let value = value.strip_prefix('#').expect("hash");
    [
        u8::from_str_radix(&value[0..2], 16).expect("red") as f64,
        u8::from_str_radix(&value[2..4], 16).expect("green") as f64,
        u8::from_str_radix(&value[4..6], 16).expect("blue") as f64,
    ]
}

fn linear(channel: f64) -> f64 {
    let channel = channel / 255.0;
    if channel <= 0.040_45 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(rgb: [f64; 3]) -> f64 {
    0.2126 * linear(rgb[0]) + 0.7152 * linear(rgb[1]) + 0.0722 * linear(rgb[2])
}

fn contrast(left: [f64; 3], right: [f64; 3]) -> f64 {
    let left = luminance(left);
    let right = luminance(right);
    let (light, dark) = if left >= right {
        (left, right)
    } else {
        (right, left)
    };
    (light + 0.05) / (dark + 0.05)
}

fn blend(foreground: [f64; 3], background: [f64; 3], opacity_pct: f32) -> [f64; 3] {
    let alpha = f64::from(opacity_pct) / 100.0;
    [
        foreground[0] * alpha + background[0] * (1.0 - alpha),
        foreground[1] * alpha + background[1] * (1.0 - alpha),
        foreground[2] * alpha + background[2] * (1.0 - alpha),
    ]
}

/// Worst-case contrast when the box is partially transparent: check it over
/// both a white and a black frame and return the lower ratio.
fn box_contrast(text: &str, box_style: &CaptionBox) -> f64 {
    let text = parse_hex(text);
    let box_color = parse_hex(&box_style.color_hex);
    let over_white = blend(box_color, [255.0, 255.0, 255.0], box_style.opacity_pct);
    let over_black = blend(box_color, [0.0, 0.0, 0.0], box_style.opacity_pct);
    contrast(text, over_white).min(contrast(text, over_black))
}

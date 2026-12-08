//! Caption style model from 03_ARCHITECTURE section 4.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};

/// A box behind or around caption text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionBox {
    /// Draw the box.
    pub enabled: bool,
    /// Box colour as `#RRGGBB`.
    pub color_hex: String,
    /// Horizontal padding as a percentage of the font size.
    pub pad_x_pct: f32,
    /// Vertical padding as a percentage of the font size.
    pub pad_y_pct: f32,
    /// Box opacity in percent.
    pub opacity_pct: f32,
    /// Corner radius as a percentage of the font size.
    pub radius_pct: f32,
}

impl Default for CaptionBox {
    fn default() -> Self {
        Self {
            enabled: false,
            color_hex: "#000000".to_string(),
            pad_x_pct: 2.0,
            pad_y_pct: 1.0,
            opacity_pct: 70.0,
            radius_pct: 8.0,
        }
    }
}

/// Schema-name alias for [`CaptionBox`].
pub type Box = CaptionBox;

/// Font family and colour.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FontStyle {
    /// Any installed family name.
    pub family: String,
    /// Text colour as `#RRGGBB`.
    pub color_hex: String,
}

impl Default for FontStyle {
    fn default() -> Self {
        Self {
            family: "Poppins".to_string(),
            color_hex: "#FFFFFF".to_string(),
        }
    }
}

/// Coloured highlight for the spoken word.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightStyle {
    /// Draw the highlight.
    pub enabled: bool,
    /// Highlight colour as `#RRGGBB`.
    pub color_hex: String,
    /// Reserved for the style editor's advanced colours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub advanced: Option<Value>,
}

impl Default for HighlightStyle {
    fn default() -> Self {
        Self {
            enabled: true,
            color_hex: "#FF6EB4".to_string(),
            advanced: None,
        }
    }
}

/// Word animation options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AnimationStyle {
    /// Master animation toggle.
    pub enabled: bool,
    /// Highlight settings.
    pub highlight: HighlightStyle,
    /// Grow the spoken word.
    pub bigger_font: bool,
    /// Float words into place.
    pub floating: bool,
    /// Per-word text box.
    #[serde(rename = "box")]
    pub box_style: CaptionBox,
}

/// Caption transition options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TransitionStyle {
    /// Master transition toggle.
    pub enabled: bool,
    /// Zoom in on entry.
    pub zoom_in: bool,
    /// Blur in on entry.
    pub blur_in: bool,
}

/// Text formatting options.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FormatStyle {
    /// Strip punctuation before rendering.
    pub remove_punctuation: bool,
    /// Render text in upper case.
    pub uppercase: bool,
    /// Italic text.
    pub italic: bool,
    /// Glow behind the text.
    pub glow: bool,
}

/// Text outline options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlineStyle {
    /// Draw an outline.
    pub enabled: bool,
    /// Outline colour as `#RRGGBB`.
    pub color_hex: String,
    /// Outline thickness in pixels.
    pub thickness_px: f32,
}

impl Default for OutlineStyle {
    fn default() -> Self {
        Self {
            enabled: true,
            color_hex: "#000000".to_string(),
            thickness_px: 2.0,
        }
    }
}

/// Position and size options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutStyle {
    /// Font size in pixels.
    pub font_size_px: f32,
    /// One or two lines.
    pub lines: u8,
    /// Maximum text width as a percentage of the frame.
    pub max_width_pct: f32,
    /// Vertical position as a percentage from the top.
    pub y_pct: f32,
    /// Platform safe-zone overlays to show in the preview.
    pub safe_zones: Vec<String>,
    /// Show borders around the text.
    pub show_borders: bool,
}

impl Default for LayoutStyle {
    fn default() -> Self {
        Self {
            font_size_px: 64.0,
            lines: 2,
            max_width_pct: 80.0,
            y_pct: 80.0,
            safe_zones: Vec::new(),
            show_borders: false,
        }
    }
}

/// Everything needed to render a caption style.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CaptionStyle {
    /// Font settings.
    pub font: FontStyle,
    /// Animation settings.
    pub animation: AnimationStyle,
    /// Transition settings.
    pub transition: TransitionStyle,
    /// Text formatting.
    pub format: FormatStyle,
    /// Outline settings.
    pub outline: OutlineStyle,
    /// Text box settings.
    #[serde(rename = "box")]
    pub box_style: CaptionBox,
    /// Layout settings.
    pub layout: LayoutStyle,
}

fn is_hex_color(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn check_percent(name: &str, value: f32) -> Result<()> {
    if !value.is_finite() || !(0.0..=100.0).contains(&value) {
        return Err(Error::Invalid(format!("{name} must be between 0 and 100")));
    }
    Ok(())
}

impl CaptionStyle {
    /// Validate colours, ranges and non-empty strings.
    pub fn validate(&self) -> Result<()> {
        if self.font.family.trim().is_empty() {
            return Err(Error::Invalid("font family is empty".to_string()));
        }
        for (name, color) in [
            ("font", &self.font.color_hex),
            ("outline", &self.outline.color_hex),
            ("box", &self.box_style.color_hex),
            ("highlight", &self.animation.highlight.color_hex),
            ("animation box", &self.animation.box_style.color_hex),
        ] {
            if !is_hex_color(color) {
                return Err(Error::Invalid(format!(
                    "{name} colour {color:?} is not #RRGGBB"
                )));
            }
        }
        if !self.outline.thickness_px.is_finite() || self.outline.thickness_px < 0.0 {
            return Err(Error::Invalid(
                "outline thickness must be zero or greater".to_string(),
            ));
        }
        if !self.layout.font_size_px.is_finite()
            || self.layout.font_size_px < 1.0
            || self.layout.font_size_px > 500.0
        {
            return Err(Error::Invalid(
                "font size must be between 1 and 500 px".to_string(),
            ));
        }
        if self.layout.lines != 1 && self.layout.lines != 2 {
            return Err(Error::Invalid("lines must be 1 or 2".to_string()));
        }
        check_percent("max width", self.layout.max_width_pct)?;
        check_percent("Y position", self.layout.y_pct)?;
        for (name, value) in [
            ("box pad X", self.box_style.pad_x_pct),
            ("box pad Y", self.box_style.pad_y_pct),
            ("box opacity", self.box_style.opacity_pct),
            ("box radius", self.box_style.radius_pct),
            ("animation box pad X", self.animation.box_style.pad_x_pct),
            ("animation box pad Y", self.animation.box_style.pad_y_pct),
            (
                "animation box opacity",
                self.animation.box_style.opacity_pct,
            ),
            ("animation box radius", self.animation.box_style.radius_pct),
        ] {
            check_percent(name, value)?;
        }
        if self
            .layout
            .safe_zones
            .iter()
            .any(|zone| zone.trim().is_empty())
        {
            return Err(Error::Invalid(
                "safe zone names must not be empty".to_string(),
            ));
        }
        Ok(())
    }
}

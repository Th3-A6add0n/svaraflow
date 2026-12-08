//! Data definitions for the two speech packs available in T2.
//!
//! A pack is data: its identifier, model file name, language, alternate
//! language, maximum VAD window and guard settings. Loading a catalog from
//! JSON means T6 can add the Indic pack without changing this module.

use serde::{Deserialize, Serialize};

use crate::guard::{GuardSettings, Script};
use crate::types::LangCode;

/// One speech pack definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SttPack {
    /// Stable pack id (`hinglish`, `global`, later `indic`).
    pub id: String,
    /// Model file name inside the data folder's `models/` directory.
    pub model_file: String,
    /// Fixed language, or `None` for Whisper auto-detection.
    #[serde(default)]
    pub language: Option<LangCode>,
    /// Alternate language token for the guard ladder.
    #[serde(default)]
    pub alternate_language: Option<LangCode>,
    /// Maximum VAD window length.
    pub max_window_ms: u32,
    /// Guard settings, including the expected script.
    pub guard: GuardSettings,
}

impl SttPack {
    /// The Hinglish pack: Apex Q8, Whisper's English token, Hindi alternate.
    pub fn hinglish() -> Self {
        Self {
            id: "hinglish".to_string(),
            model_file: "ggml-hinglish-apex-q8_0.bin".to_string(),
            language: Some(LangCode::new("hinglish")),
            alternate_language: Some(LangCode::new("hi")),
            max_window_ms: 30_000,
            guard: GuardSettings::for_script(Script::Latin),
        }
    }

    /// The Global pack: large-v3-turbo Q8, fixed language or auto-detect.
    pub fn global(language: Option<LangCode>) -> Self {
        Self {
            id: "global".to_string(),
            model_file: "ggml-large-v3-turbo-q8_0.bin".to_string(),
            language,
            alternate_language: None,
            max_window_ms: 30_000,
            guard: GuardSettings::for_script(Script::Any),
        }
    }
}

/// A catalog of speech packs loaded from JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackCatalog {
    /// Catalog schema version.
    pub schema_version: u32,
    /// Packs in catalog order.
    pub packs: Vec<SttPack>,
}

impl PackCatalog {
    /// Parse and validate a catalog.
    pub fn from_json(text: &str) -> crate::Result<Self> {
        let catalog: Self = serde_json::from_str(text)
            .map_err(|error| crate::SttError::InvalidModel(format!("pack catalog: {error}")))?;
        if catalog.schema_version != 1 {
            return Err(crate::SttError::InvalidModel(format!(
                "unsupported pack catalog schema {}",
                catalog.schema_version
            )));
        }
        if catalog.packs.is_empty() {
            return Err(crate::SttError::InvalidModel(
                "pack catalog is empty".to_string(),
            ));
        }
        let mut ids = std::collections::HashSet::new();
        for pack in &catalog.packs {
            if pack.id.trim().is_empty() || !ids.insert(pack.id.as_str()) {
                return Err(crate::SttError::InvalidModel(
                    "pack ids must be non-empty and unique".to_string(),
                ));
            }
            if pack.model_file.trim().is_empty() {
                return Err(crate::SttError::InvalidModel(format!(
                    "pack {} has no model file",
                    pack.id
                )));
            }
            if pack.max_window_ms == 0 {
                return Err(crate::SttError::InvalidModel(format!(
                    "pack {} has a zero window",
                    pack.id
                )));
            }
            if pack.max_window_ms > 30_000 {
                return Err(crate::SttError::InvalidModel(format!(
                    "pack {} window is {} ms; the card caps windows at 30000 ms",
                    pack.id, pack.max_window_ms
                )));
            }
        }
        Ok(catalog)
    }
}

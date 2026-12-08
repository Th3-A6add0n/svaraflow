//! Preset values, bundles and the migration-aware codec.

use std::marker::PhantomData;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};

/// A migration step from one schema version to the next.
pub type Migrator = fn(Value) -> Result<Value>;

/// One preset value with metadata.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preset<T> {
    /// Stable identifier, unique in a bundle.
    pub id: String,
    /// User-facing name.
    pub name: String,
    /// True for presets shipped with the app.
    pub builtin: bool,
    /// The preset value.
    pub value: T,
    /// Schema version of the value.
    pub schema_version: u32,
}

/// A file holding several presets of the same kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresetBundle<T> {
    /// Preset kind, for example `silence` or `captions`.
    pub kind: String,
    /// Bundle document version.
    pub schema_version: u32,
    /// Optional id of the recommended preset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_id: Option<String>,
    /// The presets in display order.
    pub presets: Vec<Preset<T>>,
}

impl<T> PresetBundle<T> {
    /// Find a preset by id.
    pub fn find(&self, id: &str) -> Option<&Preset<T>> {
        self.presets.iter().find(|preset| preset.id == id)
    }

    /// The preset named by `defaultId`, if it exists.
    pub fn default_preset(&self) -> Option<&Preset<T>> {
        self.default_id.as_deref().and_then(|id| self.find(id))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPreset {
    id: String,
    name: String,
    #[serde(default)]
    builtin: bool,
    value: Value,
    schema_version: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBundle {
    kind: String,
    schema_version: u32,
    #[serde(default)]
    default_id: Option<String>,
    presets: Vec<RawPreset>,
}

fn valid_slug(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        && !value.starts_with('-')
        && !value.ends_with('-')
}

fn validate_metadata(id: &str, name: &str) -> Result<()> {
    if !valid_slug(id) {
        return Err(Error::InvalidPreset(format!(
            "id {id:?} must use lowercase ASCII letters, digits and hyphens"
        )));
    }
    if name.trim().is_empty() {
        return Err(Error::InvalidPreset(format!("preset {id}: name is empty")));
    }
    Ok(())
}

/// A typed preset codec with a migration chain.
///
/// `migrations[i]` turns a version `i` value into a version `i + 1` value.
/// There may be fewer steps than the current version when no older files are
/// supported; importing a version that has no registered step is an error.
/// Importing a preset at the current version runs no migrations at all.
pub struct PresetCodec<T> {
    kind: String,
    current_version: u32,
    migrations: Vec<Migrator>,
    validate: fn(&T) -> Result<()>,
    marker: PhantomData<fn() -> T>,
}

impl<T> PresetCodec<T> {
    /// Build a codec. `kind` must be a non-empty slug; there cannot be more
    /// migration steps than the current version.
    pub fn new(
        kind: impl Into<String>,
        current_version: u32,
        migrations: Vec<Migrator>,
        validate: fn(&T) -> Result<()>,
    ) -> Result<Self> {
        let kind = kind.into();
        if !valid_slug(&kind) {
            return Err(Error::InvalidCodec(format!(
                "kind {kind:?} must be a lowercase slug"
            )));
        }
        if migrations.len() as u32 > current_version {
            return Err(Error::InvalidCodec(format!(
                "{} migration steps cannot fit before version {current_version}",
                migrations.len()
            )));
        }
        Ok(Self {
            kind,
            current_version,
            migrations,
            validate,
            marker: PhantomData,
        })
    }

    /// The kind this codec reads and writes.
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// The current value schema version.
    pub fn current_version(&self) -> u32 {
        self.current_version
    }
}

impl<T> PresetCodec<T>
where
    T: DeserializeOwned + Serialize,
{
    fn finish(&self, raw: RawPreset) -> Result<Preset<T>> {
        validate_metadata(&raw.id, &raw.name)?;
        if raw.schema_version > self.current_version {
            return Err(Error::UnsupportedVersion {
                found: raw.schema_version,
                supported: self.current_version,
            });
        }
        let mut value = raw.value;
        for version in raw.schema_version..self.current_version {
            let migration = *self.migrations.get(version as usize).ok_or_else(|| {
                Error::InvalidPreset(format!(
                    "no migration is registered from schema version {version}"
                ))
            })?;
            value = migration(value).map_err(|error| Error::Migration {
                from: version,
                message: error.to_string(),
            })?;
        }
        let value: T = serde_json::from_value(value)?;
        (self.validate)(&value)?;
        Ok(Preset {
            id: raw.id,
            name: raw.name,
            builtin: raw.builtin,
            value,
            schema_version: self.current_version,
        })
    }

    fn check(&self, preset: &Preset<T>) -> Result<()> {
        validate_metadata(&preset.id, &preset.name)?;
        if preset.schema_version != self.current_version {
            return Err(Error::InvalidPreset(format!(
                "preset {} has schema version {}, expected {}",
                preset.id, preset.schema_version, self.current_version
            )));
        }
        (self.validate)(&preset.value)
    }

    /// Import one preset, migrating older values to the current version.
    pub fn import(&self, text: &str) -> Result<Preset<T>> {
        let raw: RawPreset = serde_json::from_str(text)?;
        self.finish(raw)
    }

    /// Export one preset as pretty JSON.
    pub fn export(&self, preset: &Preset<T>) -> Result<String> {
        self.check(preset)?;
        Ok(serde_json::to_string_pretty(preset)?)
    }

    /// Export a bundle of presets as pretty JSON.
    pub fn export_bundle(&self, presets: &[Preset<T>], default_id: Option<&str>) -> Result<String>
    where
        T: Clone,
    {
        if presets.is_empty() {
            return Err(Error::InvalidPreset(
                "a bundle needs at least one preset".to_string(),
            ));
        }
        let mut seen = std::collections::HashSet::new();
        for preset in presets {
            self.check(preset)?;
            if !seen.insert(preset.id.as_str()) {
                return Err(Error::InvalidPreset(format!(
                    "duplicate preset id {}",
                    preset.id
                )));
            }
        }
        if let Some(default_id) = default_id {
            if !seen.contains(default_id) {
                return Err(Error::InvalidPreset(format!(
                    "default preset {default_id} is not in the bundle"
                )));
            }
        }
        let bundle = PresetBundle {
            kind: self.kind.clone(),
            schema_version: self.current_version,
            default_id: default_id.map(str::to_owned),
            presets: presets.to_vec(),
        };
        Ok(serde_json::to_string_pretty(&bundle)?)
    }

    /// Import a bundle, migrating every older preset to the current version.
    pub fn import_bundle(&self, text: &str) -> Result<PresetBundle<T>> {
        let raw: RawBundle = serde_json::from_str(text)?;
        if raw.kind != self.kind {
            return Err(Error::InvalidPreset(format!(
                "bundle kind {:?} does not match {:?}",
                raw.kind, self.kind
            )));
        }
        if raw.schema_version != self.current_version {
            return Err(Error::UnsupportedVersion {
                found: raw.schema_version,
                supported: self.current_version,
            });
        }
        if raw.presets.is_empty() {
            return Err(Error::InvalidPreset(
                "a bundle needs at least one preset".to_string(),
            ));
        }
        let mut seen = std::collections::HashSet::new();
        let mut presets = Vec::with_capacity(raw.presets.len());
        for raw_preset in raw.presets {
            let preset = self.finish(raw_preset)?;
            if !seen.insert(preset.id.clone()) {
                return Err(Error::InvalidPreset(format!(
                    "duplicate preset id {}",
                    preset.id
                )));
            }
            presets.push(preset);
        }
        if let Some(default_id) = &raw.default_id {
            if !seen.contains(default_id) {
                return Err(Error::InvalidPreset(format!(
                    "default preset {default_id} is not in the bundle"
                )));
            }
        }
        Ok(PresetBundle {
            kind: self.kind.clone(),
            schema_version: self.current_version,
            default_id: raw.default_id,
            presets,
        })
    }
}

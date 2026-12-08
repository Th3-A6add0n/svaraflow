//! Generic presets with validation and a versioned migration chain.

#![deny(missing_docs)]

mod error;
mod preset;

pub use error::{Error, Result};
pub use preset::{Migrator, Preset, PresetBundle, PresetCodec};

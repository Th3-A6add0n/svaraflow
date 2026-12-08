//! Transcript data types from 03_ARCHITECTURE section 4.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Time and confidence for an estimated word added by a user.
pub const DEFAULT_ESTIMATED_WORD_MS: u64 = 200;

/// One spoken word.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Word {
    /// Text of the word.
    pub text: String,
    /// Inclusive start in milliseconds.
    pub start_ms: u64,
    /// Exclusive end in milliseconds.
    pub end_ms: u64,
    /// True when the timing is estimated (SRT import or a user-added word).
    pub estimated: bool,
    /// Optional decoder confidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f32>,
}

impl Word {
    /// Create a word with no confidence.
    pub fn new(text: impl Into<String>, start_ms: u64, end_ms: u64, estimated: bool) -> Self {
        Self {
            text: text.into(),
            start_ms,
            end_ms,
            estimated,
            confidence: None,
        }
    }
}

/// A caption chunk: one or more words shown together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chunk {
    /// Unique chunk identifier.
    pub id: String,
    /// Words in spoken order.
    pub words: Vec<Word>,
    /// Hidden chunks are excluded from the output.
    pub hidden: bool,
    /// Locked chunks survive a re-flow.
    pub locked: bool,
    /// Optional pre-computed line layout from the caption flow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<Vec<Vec<String>>>,
    /// Optional display start chosen by the flow; defaults to the first word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_start_ms: Option<u64>,
    /// Optional display end chosen by the flow; defaults to the last word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_end_ms: Option<u64>,
}

impl Chunk {
    /// Create a visible, unlocked chunk.
    pub fn new(id: impl Into<String>, words: Vec<Word>) -> Self {
        Self {
            id: id.into(),
            words,
            hidden: false,
            locked: false,
            lines: None,
            display_start_ms: None,
            display_end_ms: None,
        }
    }

    /// Start time of the first word, if any.
    pub fn start_ms(&self) -> Option<u64> {
        self.words.first().map(|word| word.start_ms)
    }

    /// End time of the last word, if any.
    pub fn end_ms(&self) -> Option<u64> {
        self.words.last().map(|word| word.end_ms)
    }
}

/// Where a transcript came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranscriptSource {
    /// Produced by a speech engine.
    Generated,
    /// Imported from an SRT file.
    Srt,
}

/// A decode guard action recorded during transcription.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuardEvent {
    /// Start of the affected window in milliseconds.
    pub window_start_ms: u64,
    /// What the guard did.
    pub action: String,
}

/// A full transcript.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transcript {
    /// Unique transcript identifier.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Origin.
    pub source: TranscriptSource,
    /// Language code or name.
    pub language: String,
    /// Pack identifier, empty for imported SRTs.
    pub pack: String,
    /// Chunks in timeline order.
    pub chunks: Vec<Chunk>,
    /// ISO-8601 creation time supplied by the caller.
    pub created_at: String,
    /// Guard actions from the speech engine.
    #[serde(default)]
    pub guard_events: Vec<GuardEvent>,
}

impl Transcript {
    /// Build a transcript from chunks with no guard events.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        source: TranscriptSource,
        language: impl Into<String>,
        pack: impl Into<String>,
        created_at: impl Into<String>,
        chunks: Vec<Chunk>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            source,
            language: language.into(),
            pack: pack.into(),
            chunks,
            created_at: created_at.into(),
            guard_events: Vec::new(),
        }
    }

    /// Check every invariant the editor and the host rely on.
    ///
    /// Requires unique non-empty chunk ids and globally monotonic,
    /// non-overlapping, non-zero-length words.
    pub fn validate(&self) -> Result<()> {
        let mut ids = std::collections::HashSet::new();
        let mut previous_end: Option<u64> = None;
        for chunk in &self.chunks {
            if chunk.id.trim().is_empty() {
                return Err(Error::Invalid("chunk id is empty".to_string()));
            }
            if !ids.insert(chunk.id.as_str()) {
                return Err(Error::Invalid(format!("duplicate chunk id {}", chunk.id)));
            }
            for word in &chunk.words {
                if word.start_ms >= word.end_ms {
                    return Err(Error::Invalid(format!(
                        "chunk {}: word {:?} has zero or negative length",
                        chunk.id, word.text
                    )));
                }
                if let Some(end) = previous_end {
                    if word.start_ms < end {
                        return Err(Error::Invalid(format!(
                            "chunk {}: word {:?} overlaps the previous word",
                            chunk.id, word.text
                        )));
                    }
                }
                previous_end = Some(word.end_ms);
            }
            match (chunk.display_start_ms, chunk.display_end_ms) {
                (Some(start), Some(end)) if start < end => {}
                (None, None) => {}
                _ => {
                    return Err(Error::Invalid(format!(
                        "chunk {}: display times must be both set and ordered",
                        chunk.id
                    )));
                }
            }
        }
        Ok(())
    }
}

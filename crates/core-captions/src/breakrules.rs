//! Per-language line-break rules loaded from `assets/breakrules/<lang>.json`.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Words and syntax hints used by the caption flow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakRules {
    /// Language code this file is for.
    pub language: String,
    /// Words that should not end a line.
    #[serde(default)]
    pub not_line_end: Vec<String>,
    /// Words that should not start a line.
    #[serde(default)]
    pub not_line_start: Vec<String>,
    /// Words that introduce a clause; a break before them is preferred.
    #[serde(default)]
    pub conjunctions: Vec<String>,
}

impl BreakRules {
    /// Rules with empty lists.
    pub fn empty(language: impl Into<String>) -> Self {
        Self {
            language: language.into(),
            not_line_end: Vec::new(),
            not_line_start: Vec::new(),
            conjunctions: Vec::new(),
        }
    }

    /// Parse and validate a rule file.
    pub fn from_json(text: &str) -> Result<Self> {
        let mut rules: Self = serde_json::from_str(text)?;
        rules.language = rules.language.trim().to_lowercase();
        if rules.language.is_empty() {
            return Err(Error::Invalid("break rules have no language".to_string()));
        }
        for list in [
            &mut rules.not_line_end,
            &mut rules.not_line_start,
            &mut rules.conjunctions,
        ] {
            for entry in list.iter_mut() {
                *entry = entry.trim().to_lowercase();
            }
            if list.iter().any(|entry| entry.is_empty()) {
                return Err(Error::Invalid(format!(
                    "{}: break rule lists must not contain empty entries",
                    rules.language
                )));
            }
        }
        Ok(rules)
    }

    /// Read and validate a rule file.
    pub fn load(path: impl AsRef<std::path::Path>) -> Result<Self> {
        let text = std::fs::read_to_string(path)?;
        Self::from_json(&text)
    }

    /// True when `word` must not end a line.
    pub fn blocks_line_end(&self, word: &str) -> bool {
        contains(&self.not_line_end, word)
    }

    /// True when `word` must not start a line.
    pub fn blocks_line_start(&self, word: &str) -> bool {
        contains(&self.not_line_start, word)
    }

    /// True when `word` is a conjunction or clause opener.
    pub fn is_conjunction(&self, word: &str) -> bool {
        contains(&self.conjunctions, word)
    }
}

fn normalized(word: &str) -> String {
    word.trim_matches(|character: char| {
        matches!(
            character,
            '.' | ','
                | '!'
                | '?'
                | ';'
                | ':'
                | '"'
                | '\''
                | '…'
                | '।'
                | '॥'
                | '؟'
                | '۔'
                | '،'
                | '؛'
        )
    })
    .to_lowercase()
}

fn contains(list: &[String], word: &str) -> bool {
    let word = normalized(word);
    !word.is_empty() && list.iter().any(|entry| entry == &word)
}

//! Reversible transcript editing with a bounded undo history.

use crate::error::{Error, Result};
use crate::types::{Chunk, Transcript, Word, DEFAULT_ESTIMATED_WORD_MS};

/// Maximum number of undo steps kept. The card requires at least 200.
pub const HISTORY_LIMIT: usize = 256;

const DEFAULT_MERGE_GAP_MS: u64 = 400;

const PUNCTUATION: &[char] = &[
    '.', ',', '!', '?', ';', ':', '\'', '"', '(', ')', '[', ']', '{', '}', '<', '>', '…', '—', '–',
    '-', '।', '॥', '“', '”', '‘', '’',
];

#[derive(Debug, Clone)]
enum ChunkChange {
    Replace {
        index: usize,
        before: Chunk,
        after: Chunk,
    },
    Splice {
        index: usize,
        before: Vec<Chunk>,
        after: Vec<Chunk>,
    },
}

fn apply_changes(chunks: &mut Vec<Chunk>, changes: &[ChunkChange], forward: bool) {
    // Changes are recorded against the pre-edit indices. Applying them from
    // the highest index down keeps every index valid, and structural edits use
    // one splice per operation so indices cannot collide.
    for change in changes.iter().rev() {
        match change {
            ChunkChange::Replace {
                index,
                before,
                after,
            } => {
                chunks[*index] = if forward {
                    after.clone()
                } else {
                    before.clone()
                };
            }
            ChunkChange::Splice {
                index,
                before,
                after,
            } => {
                let (remove_len, insert) = if forward {
                    (before.len(), after)
                } else {
                    (after.len(), before)
                };
                chunks.splice(*index..*index + remove_len, insert.iter().cloned());
            }
        }
    }
}

fn replace_in_text(
    text: &str,
    query: &str,
    replacement: &str,
    match_case: bool,
) -> (String, usize) {
    if query.is_empty() {
        return (text.to_string(), 0);
    }
    if match_case {
        let count = text.matches(query).count();
        return (text.replace(query, replacement), count);
    }
    let lowered_text = text.to_lowercase();
    let lowered_query = query.to_lowercase();
    if lowered_text.len() != text.len() || lowered_query.len() != query.len() {
        // Unicode case folding changed the byte length, so folded offsets do
        // not map back safely. Fall back to an exact match for this word.
        let count = text.matches(query).count();
        return (text.replace(query, replacement), count);
    }
    let mut result = String::with_capacity(text.len());
    let mut last = 0_usize;
    let mut count = 0_usize;
    for (index, _) in lowered_text.match_indices(&lowered_query) {
        if index < last {
            continue;
        }
        result.push_str(&text[last..index]);
        result.push_str(replacement);
        last = index + query.len();
        count += 1;
    }
    result.push_str(&text[last..]);
    (result, count)
}

fn strip_punctuation(text: &str) -> String {
    text.chars()
        .filter(|character| !PUNCTUATION.contains(character))
        .collect::<String>()
        .trim()
        .to_string()
}

/// A transcript plus its undo and redo history.
#[derive(Debug, Clone)]
pub struct Editor {
    transcript: Transcript,
    undo: Vec<Vec<ChunkChange>>,
    redo: Vec<Vec<ChunkChange>>,
    next_id: u64,
}

impl Editor {
    /// Wrap a valid transcript.
    pub fn new(transcript: Transcript) -> Result<Self> {
        transcript.validate()?;
        Ok(Self {
            transcript,
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 1,
        })
    }

    /// The current transcript.
    pub fn transcript(&self) -> &Transcript {
        &self.transcript
    }

    /// Consume the editor and return the transcript.
    pub fn into_transcript(self) -> Transcript {
        self.transcript
    }

    /// Whether there is an edit to undo.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether there is an edit to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Number of stored undo steps.
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    /// Undo the last edit. Returns false when the history is empty.
    pub fn undo(&mut self) -> bool {
        let Some(changes) = self.undo.pop() else {
            return false;
        };
        apply_changes(&mut self.transcript.chunks, &changes, false);
        self.redo.push(changes);
        true
    }

    /// Redo the last undone edit. Returns false when there is nothing to redo.
    pub fn redo(&mut self) -> bool {
        let Some(changes) = self.redo.pop() else {
            return false;
        };
        apply_changes(&mut self.transcript.chunks, &changes, true);
        self.undo.push(changes);
        true
    }

    fn fresh_id(&mut self) -> String {
        loop {
            let id = format!("c{}", self.next_id);
            self.next_id += 1;
            if !self.transcript.chunks.iter().any(|chunk| chunk.id == id) {
                return id;
            }
        }
    }

    fn chunk_index(&self, id: &str) -> Result<usize> {
        self.transcript
            .chunks
            .iter()
            .position(|chunk| chunk.id == id)
            .ok_or_else(|| Error::UnknownChunk(id.to_string()))
    }

    fn record(&mut self, changes: Vec<ChunkChange>) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        apply_changes(&mut self.transcript.chunks, &changes, true);
        if let Err(error) = self.transcript.validate() {
            apply_changes(&mut self.transcript.chunks, &changes, false);
            return Err(error);
        }
        self.undo.push(changes);
        if self.undo.len() > HISTORY_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        Ok(())
    }

    /// Split a chunk before `word_index`, which must be strictly inside it.
    /// Returns the new right-hand chunk id.
    pub fn split_chunk(&mut self, chunk_id: &str, word_index: usize) -> Result<String> {
        let index = self.chunk_index(chunk_id)?;
        let original = self.transcript.chunks[index].clone();
        if word_index == 0 || word_index >= original.words.len() {
            return Err(Error::InvalidEdit(format!(
                "split index {word_index} is not inside chunk {chunk_id}"
            )));
        }
        let right_id = self.fresh_id();
        let mut left = original.clone();
        left.locked = true;
        let right_words = left.words.split_off(word_index);
        left.lines = None;
        left.display_start_ms = None;
        left.display_end_ms = None;
        let right = Chunk {
            id: right_id.clone(),
            words: right_words,
            hidden: original.hidden,
            locked: true,
            lines: None,
            display_start_ms: None,
            display_end_ms: None,
        };
        self.record(vec![ChunkChange::Splice {
            index,
            before: vec![original],
            after: vec![left, right],
        }])?;
        Ok(right_id)
    }

    /// Split chunks with the default character set ". , ?".
    pub fn split_chunks_by_default_characters(&mut self) -> Result<usize> {
        self.split_chunks_by_characters(". , ?")
    }

    /// Split chunks after words ending in any non-whitespace character from
    /// `delimiters` (for example ". , ?"). Returns the number of new chunks.
    pub fn split_chunks_by_characters(&mut self, delimiters: &str) -> Result<usize> {
        let delimiters: Vec<char> = delimiters
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();
        if delimiters.is_empty() {
            return Err(Error::InvalidEdit(
                "at least one split character is required".to_string(),
            ));
        }

        let original = self.transcript.chunks.clone();
        let mut first: Option<usize> = None;
        let mut after: Vec<Chunk> = Vec::new();
        let mut created = 0_usize;

        for (index, chunk) in original.iter().enumerate() {
            let points: Vec<usize> = chunk
                .words
                .iter()
                .enumerate()
                .take(chunk.words.len().saturating_sub(1))
                .filter(|(_, word)| {
                    word.text
                        .trim_end()
                        .chars()
                        .last()
                        .is_some_and(|last| delimiters.contains(&last))
                })
                .map(|(word_index, _)| word_index + 1)
                .collect();
            if points.is_empty() {
                if first.is_some() {
                    after.push(chunk.clone());
                }
                continue;
            }
            if first.is_none() {
                first = Some(index);
            }
            let mut start = 0;
            let mut pieces: Vec<(usize, usize)> = points
                .iter()
                .map(|point| {
                    let range = (start, *point);
                    start = *point;
                    range
                })
                .collect();
            pieces.push((start, chunk.words.len()));
            for (part_index, (from, to)) in pieces.into_iter().enumerate() {
                if to <= from {
                    continue;
                }
                let id = if part_index == 0 {
                    chunk.id.clone()
                } else {
                    self.fresh_id()
                };
                after.push(Chunk {
                    id,
                    words: chunk.words[from..to].to_vec(),
                    hidden: chunk.hidden,
                    locked: true,
                    lines: None,
                    display_start_ms: None,
                    display_end_ms: None,
                });
                if part_index > 0 {
                    created += 1;
                }
            }
        }

        let Some(first) = first else {
            return Ok(0);
        };
        let before = original[first..].to_vec();
        self.record(vec![ChunkChange::Splice {
            index: first,
            before,
            after,
        }])?;
        Ok(created)
    }

    /// Join two adjacent chunks. The left chunk's id and flags are kept.
    pub fn join_chunks(&mut self, left_id: &str, right_id: &str) -> Result<()> {
        let left_index = self.chunk_index(left_id)?;
        let right_index = self.chunk_index(right_id)?;
        if right_index != left_index + 1 {
            return Err(Error::InvalidEdit(format!(
                "chunks {left_id} and {right_id} are not adjacent"
            )));
        }
        let left = self.transcript.chunks[left_index].clone();
        let right = self.transcript.chunks[right_index].clone();
        if left.hidden || right.hidden {
            return Err(Error::InvalidEdit(
                "hidden chunks are barriers and cannot be joined".to_string(),
            ));
        }
        let mut merged = left.clone();
        merged.words.extend(right.words.iter().cloned());
        merged.locked = true;
        merged.lines = None;
        merged.display_start_ms = None;
        merged.display_end_ms = None;
        self.record(vec![ChunkChange::Splice {
            index: left_index,
            before: vec![left, right],
            after: vec![merged],
        }])
    }

    /// Insert a word with estimated timing between its neighbours.
    ///
    /// The new word uses the gap between the surrounding words, capped at
    /// [`DEFAULT_ESTIMATED_WORD_MS`]. If the neighbours touch, the edit is
    /// rejected because a zero-length word is not valid.
    pub fn add_word(
        &mut self,
        chunk_id: &str,
        index: usize,
        text: impl Into<String>,
    ) -> Result<Word> {
        let chunk_index = self.chunk_index(chunk_id)?;
        let before = self.transcript.chunks[chunk_index].clone();
        if index > before.words.len() {
            return Err(Error::InvalidEdit(format!(
                "word index {index} is outside chunk {chunk_id}"
            )));
        }

        let previous_end = if index > 0 {
            before.words[index - 1].end_ms
        } else {
            self.transcript.chunks[..chunk_index]
                .iter()
                .rev()
                .find_map(|chunk| chunk.words.last().map(|word| word.end_ms))
                .unwrap_or(0)
        };
        let next_start = if index < before.words.len() {
            Some(before.words[index].start_ms)
        } else {
            self.transcript.chunks[chunk_index + 1..]
                .iter()
                .find_map(|chunk| chunk.words.first().map(|word| word.start_ms))
        };

        let (start, end) = match next_start {
            Some(next_start) => {
                if next_start <= previous_end {
                    return Err(Error::InvalidEdit(
                        "there is no timing gap for the new word".to_string(),
                    ));
                }
                let end = previous_end
                    .saturating_add(DEFAULT_ESTIMATED_WORD_MS)
                    .min(next_start);
                if end <= previous_end {
                    return Err(Error::InvalidEdit(
                        "there is no timing gap for the new word".to_string(),
                    ));
                }
                (previous_end, end)
            }
            None => (
                previous_end,
                previous_end.saturating_add(DEFAULT_ESTIMATED_WORD_MS),
            ),
        };

        let word = Word::new(text, start, end, true);
        let mut after = before.clone();
        after.words.insert(index, word.clone());
        after.locked = true;
        after.lines = None;
        after.display_start_ms = None;
        after.display_end_ms = None;
        self.record(vec![ChunkChange::Replace {
            index: chunk_index,
            before,
            after,
        }])?;
        Ok(word)
    }

    /// Remove a word and return it for the inverse step.
    pub fn remove_word(&mut self, chunk_id: &str, index: usize) -> Result<Word> {
        let chunk_index = self.chunk_index(chunk_id)?;
        let before = self.transcript.chunks[chunk_index].clone();
        if index >= before.words.len() {
            return Err(Error::InvalidEdit(format!(
                "word index {index} is outside chunk {chunk_id}"
            )));
        }
        let mut after = before.clone();
        let word = after.words.remove(index);
        after.locked = true;
        after.lines = None;
        after.display_start_ms = None;
        after.display_end_ms = None;
        if after.words.is_empty() {
            self.record(vec![ChunkChange::Splice {
                index: chunk_index,
                before: vec![before],
                after: Vec::new(),
            }])?;
            return Ok(word);
        }
        self.record(vec![ChunkChange::Replace {
            index: chunk_index,
            before,
            after,
        }])?;
        Ok(word)
    }

    /// Replace the text of one word. Timings are unchanged.
    pub fn edit_word_text(
        &mut self,
        chunk_id: &str,
        index: usize,
        text: impl Into<String>,
    ) -> Result<()> {
        let chunk_index = self.chunk_index(chunk_id)?;
        let before = self.transcript.chunks[chunk_index].clone();
        if index >= before.words.len() {
            return Err(Error::InvalidEdit(format!(
                "word index {index} is outside chunk {chunk_id}"
            )));
        }
        let text = text.into();
        if before.words[index].text == text {
            return Ok(());
        }
        let mut after = before.clone();
        after.words[index].text = text;
        after.locked = true;
        after.lines = None;
        self.record(vec![ChunkChange::Replace {
            index: chunk_index,
            before,
            after,
        }])
    }

    /// Replace all occurrences. `match_case` selects case-sensitive matching.
    /// Returns the number of replacements.
    pub fn find_replace(
        &mut self,
        query: &str,
        replacement: &str,
        match_case: bool,
    ) -> Result<usize> {
        if query.is_empty() {
            return Ok(0);
        }
        let mut changes = Vec::new();
        let mut total = 0_usize;
        for (index, chunk) in self.transcript.chunks.iter().enumerate() {
            let mut replaced = chunk.clone();
            let mut chunk_count = 0_usize;
            for word in &mut replaced.words {
                let (text, count) = replace_in_text(&word.text, query, replacement, match_case);
                if count > 0 {
                    word.text = text;
                    chunk_count += count;
                }
            }
            if chunk_count > 0 {
                replaced.locked = true;
                replaced.lines = None;
                changes.push(ChunkChange::Replace {
                    index,
                    before: chunk.clone(),
                    after: replaced,
                });
                total += chunk_count;
            }
        }
        self.record(changes)?;
        Ok(total)
    }

    /// Remove punctuation characters from every word. Returns the number of
    /// words whose text changed.
    pub fn remove_punctuation(&mut self) -> Result<usize> {
        let mut changes = Vec::new();
        let mut changed = 0_usize;
        for (index, chunk) in self.transcript.chunks.iter().enumerate() {
            let mut replaced = chunk.clone();
            let mut chunk_changed = false;
            for word in &mut replaced.words {
                let text = strip_punctuation(&word.text);
                if text != word.text {
                    word.text = text;
                    chunk_changed = true;
                    changed += 1;
                }
            }
            if chunk_changed {
                replaced.locked = true;
                replaced.lines = None;
                changes.push(ChunkChange::Replace {
                    index,
                    before: chunk.clone(),
                    after: replaced,
                });
            }
        }
        self.record(changes)?;
        Ok(changed)
    }

    /// Set the hidden flag of a chunk.
    pub fn set_hidden(&mut self, chunk_id: &str, hidden: bool) -> Result<()> {
        let index = self.chunk_index(chunk_id)?;
        let before = self.transcript.chunks[index].clone();
        let mut after = before.clone();
        after.hidden = hidden;
        self.record(vec![ChunkChange::Replace {
            index,
            before,
            after,
        }])
    }

    /// Hide a chunk from the output.
    pub fn hide_chunk(&mut self, chunk_id: &str) -> Result<()> {
        self.set_hidden(chunk_id, true)
    }

    /// Show a hidden chunk again.
    pub fn show_chunk(&mut self, chunk_id: &str) -> Result<()> {
        self.set_hidden(chunk_id, false)
    }

    /// Remove a whole chunk. Returns it for diagnostics and the inverse step.
    pub fn delete_chunk(&mut self, chunk_id: &str) -> Result<Chunk> {
        let index = self.chunk_index(chunk_id)?;
        let chunk = self.transcript.chunks[index].clone();
        self.record(vec![ChunkChange::Splice {
            index,
            before: vec![chunk.clone()],
            after: Vec::new(),
        }])?;
        Ok(chunk)
    }

    /// Change the transcript display name. This is metadata, not an undoable
    /// edit, so the history is unchanged.
    pub fn rename(&mut self, name: impl Into<String>) -> Result<()> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(Error::InvalidEdit(
                "a transcript name must not be empty".to_string(),
            ));
        }
        self.transcript.name = name.trim().to_string();
        Ok(())
    }

    /// Set the locked flag of a chunk.
    pub fn set_locked(&mut self, chunk_id: &str, locked: bool) -> Result<()> {
        let index = self.chunk_index(chunk_id)?;
        let before = self.transcript.chunks[index].clone();
        let mut after = before.clone();
        after.locked = locked;
        self.record(vec![ChunkChange::Replace {
            index,
            before,
            after,
        }])
    }

    /// Lock a chunk so a later re-flow keeps it.
    pub fn lock_chunk(&mut self, chunk_id: &str) -> Result<()> {
        self.set_locked(chunk_id, true)
    }

    /// Unlock a chunk.
    pub fn unlock_chunk(&mut self, chunk_id: &str) -> Result<()> {
        self.set_locked(chunk_id, false)
    }

    /// Merge adjacent chunks whose gap is at most `gap_ms` (400 ms by
    /// default). Locked chunks are barriers and are never merged. Returns the
    /// number of chunks merged away.
    pub fn merge_nearby(&mut self, gap_ms: Option<u64>) -> Result<usize> {
        let threshold = gap_ms.unwrap_or(DEFAULT_MERGE_GAP_MS);
        let chunks = self.transcript.chunks.clone();
        let mut after: Vec<Chunk> = Vec::new();
        let mut first: Option<usize> = None;
        let mut merged_away = 0_usize;

        let mut index = 0;
        while index < chunks.len() {
            let mut current = chunks[index].clone();
            let mut next = index;
            while next + 1 < chunks.len()
                && !current.locked
                && !chunks[next + 1].locked
                && !current.hidden
                && !chunks[next + 1].hidden
                && !current.words.is_empty()
                && !chunks[next + 1].words.is_empty()
            {
                let gap = chunks[next + 1].words[0]
                    .start_ms
                    .saturating_sub(current.end_ms().unwrap_or(0));
                if gap > threshold {
                    break;
                }
                current.words.extend(chunks[next + 1].words.iter().cloned());
                current.lines = None;
                current.display_start_ms = None;
                current.display_end_ms = None;
                next += 1;
            }
            if next > index {
                current.locked = true;
                if first.is_none() {
                    first = Some(index);
                }
                merged_away += next - index;
                after.push(current);
            } else if first.is_some() {
                after.push(chunks[index].clone());
            }
            index = next + 1;
        }

        let Some(first) = first else {
            return Ok(0);
        };
        let before = chunks[first..].to_vec();
        self.record(vec![ChunkChange::Splice {
            index: first,
            before,
            after,
        }])?;
        Ok(merged_away)
    }
}

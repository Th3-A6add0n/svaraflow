//! SRT import and export.
//!
//! SRT carries only cue timing. Imported words therefore receive evenly
//! spread, estimated timings inside their cue. Export uses the first and last
//! word of each visible chunk as the cue range; word-level timing cannot be
//! recovered from SRT.

use crate::error::{Error, Result};
use crate::types::{Chunk, Transcript, TranscriptSource, Word};

const BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

fn strip_bom(input: &[u8]) -> &[u8] {
    input.strip_prefix(BOM).unwrap_or(input)
}

/// Parse SRT bytes into chunks.
///
/// Accepts UTF-8 with or without a BOM, LF and CRLF line endings, optional cue
/// numbers and multi-line cue text. A malformed timestamp, a cue whose end is
/// not after its start, or a cue too short for its words returns an error with
/// the one-based line number.
pub fn parse_srt(input: &[u8]) -> Result<Vec<Chunk>> {
    let bytes = strip_bom(input);
    let text = std::str::from_utf8(bytes).map_err(|error| Error::Srt {
        line: 0,
        message: format!("input is not UTF-8: {error}"),
    })?;
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");

    let mut blocks: Vec<Vec<(usize, &str)>> = Vec::new();
    let mut current: Vec<(usize, &str)> = Vec::new();
    for (index, line) in normalized.lines().enumerate() {
        let line_number = index + 1;
        if line.trim().is_empty() {
            if !current.is_empty() {
                blocks.push(std::mem::take(&mut current));
            }
        } else {
            current.push((line_number, line));
        }
    }
    if !current.is_empty() {
        blocks.push(current);
    }

    let mut chunks = Vec::new();
    let mut cue_number = 0_usize;
    for block in blocks {
        let timestamp_index = block
            .iter()
            .position(|(_, line)| line.contains("-->"))
            .ok_or_else(|| Error::Srt {
                line: block.first().map(|(line, _)| *line).unwrap_or(0),
                message: "cue has no timestamp line".to_string(),
            })?;
        let (timestamp_line, timestamp_text) = block[timestamp_index];
        let (start, end) = parse_timestamp_pair(timestamp_text, timestamp_line)?;
        if end <= start {
            return Err(Error::Srt {
                line: timestamp_line,
                message: "cue end is not after its start".to_string(),
            });
        }

        let text: String = block[timestamp_index + 1..]
            .iter()
            .map(|(_, line)| *line)
            .collect::<Vec<_>>()
            .join("\n");
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        let count = words.len() as u64;
        let duration = end - start;
        if duration < count {
            return Err(Error::Srt {
                line: timestamp_line,
                message: format!("cue is too short for {count} words"),
            });
        }

        cue_number += 1;
        let words = words
            .iter()
            .enumerate()
            .map(|(index, text)| {
                let offset = (u128::from(duration) * index as u128 / u128::from(count)) as u64;
                let next = (u128::from(duration) * (index as u128 + 1) / u128::from(count)) as u64;
                Word::new(*text, start + offset, start + next, true)
            })
            .collect();
        chunks.push(Chunk::new(format!("srt-{cue_number}"), words));
    }

    Ok(chunks)
}

/// Import an SRT file into a transcript with source [`TranscriptSource::Srt`]
/// and language `unknown`.
pub fn transcript_from_srt(
    id: impl Into<String>,
    name: impl Into<String>,
    created_at: impl Into<String>,
    input: &[u8],
) -> Result<Transcript> {
    let chunks = parse_srt(input)?;
    let transcript = Transcript::new(
        id,
        name,
        TranscriptSource::Srt,
        "unknown",
        "",
        created_at,
        chunks,
    );
    transcript.validate()?;
    Ok(transcript)
}

fn parse_timestamp_pair(line: &str, line_number: usize) -> Result<(u64, u64)> {
    let (left, right) = line.split_once("-->").ok_or_else(|| Error::Srt {
        line: line_number,
        message: "timestamp line has no -->".to_string(),
    })?;
    let start = parse_timestamp(left).ok_or_else(|| Error::Srt {
        line: line_number,
        message: format!("malformed start timestamp {:?}", left.trim()),
    })?;
    let end = parse_timestamp(right).ok_or_else(|| Error::Srt {
        line: line_number,
        message: format!("malformed end timestamp {:?}", right.trim()),
    })?;
    Ok((start, end))
}

fn parse_timestamp(value: &str) -> Option<u64> {
    let value = value.trim();
    let (clock, millis) = value.rsplit_once([',', '.'])?;
    if millis.len() != 3 || !millis.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let millis: u64 = millis.parse().ok()?;
    let mut parts = clock.split(':');
    let hours: u64 = parts.next()?.parse().ok()?;
    let minutes: u64 = parts.next()?.parse().ok()?;
    let seconds: u64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || minutes >= 60 || seconds >= 60 {
        return None;
    }
    let total_seconds = hours
        .checked_mul(3600)?
        .checked_add(minutes.checked_mul(60)?)?
        .checked_add(seconds)?;
    total_seconds.checked_mul(1000)?.checked_add(millis)
}

fn format_timestamp(milliseconds: u64) -> String {
    let hours = milliseconds / 3_600_000;
    let minutes = (milliseconds / 60_000) % 60;
    let seconds = (milliseconds / 1_000) % 60;
    let millis = milliseconds % 1_000;
    format!("{hours:02}:{minutes:02}:{seconds:02},{millis:03}")
}

/// Write visible chunks as SRT.
///
/// Hidden chunks and chunks without words are skipped. When a chunk carries a
/// line layout it is written as displayed; otherwise words are joined with
/// spaces. The transcript must be valid.
pub fn write_srt(transcript: &Transcript) -> Result<String> {
    transcript.validate()?;
    let mut output = String::new();
    let mut cue_number = 0_usize;
    for chunk in &transcript.chunks {
        if chunk.hidden || chunk.words.is_empty() {
            continue;
        }
        let text = match &chunk.lines {
            Some(lines) if !lines.is_empty() => lines
                .iter()
                .map(|line| line.join(" "))
                .collect::<Vec<_>>()
                .join("\n"),
            _ => chunk
                .words
                .iter()
                .map(|word| word.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        cue_number += 1;
        let start = chunk
            .display_start_ms
            .unwrap_or_else(|| chunk.words.first().expect("checked").start_ms);
        let end = chunk
            .display_end_ms
            .unwrap_or_else(|| chunk.words.last().expect("checked").end_ms);
        if end <= start {
            continue;
        }
        output.push_str(&format!(
            "{cue_number}\n{} --> {}\n{text}\n\n",
            format_timestamp(start),
            format_timestamp(end)
        ));
    }
    if output.is_empty() {
        return Ok(String::new());
    }
    output.truncate(output.trim_end().len());
    output.push('\n');
    Ok(output)
}

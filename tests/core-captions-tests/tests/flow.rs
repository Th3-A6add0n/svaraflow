//! Caption flow golden, invariant and property tests.

mod common;

use core_captions::{
    boundary_f1, display_width, flow, BreakRules, Chunk, Editor, FlowResult, FlowSettings,
    FlowStyle, Transcript, TranscriptSource,
};
use proptest::prelude::*;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Fixture {
    language: String,
    settings: FlowSettings,
    chunks: Vec<Chunk>,
}

fn fixture(text: &str) -> Fixture {
    serde_json::from_str(text).expect("fixture JSON")
}

fn rules(language: &str) -> BreakRules {
    let text = match language {
        "hinglish" => include_str!("../../../assets/breakrules/hinglish.json"),
        "en" => include_str!("../../../assets/breakrules/en.json"),
        "zh" => include_str!("../../../assets/breakrules/zh.json"),
        "th" => include_str!("../../../assets/breakrules/th.json"),
        "hi" => include_str!("../../../assets/breakrules/hi.json"),
        "ar" => include_str!("../../../assets/breakrules/ar.json"),
        _ => include_str!("../../../assets/breakrules/default.json"),
    };
    BreakRules::from_json(text).expect("break rules")
}

fn run(fixture: &Fixture) -> FlowResult {
    flow(
        &fixture.chunks,
        &fixture.language,
        &fixture.settings,
        &rules(&fixture.language),
    )
    .expect("flow")
}

fn transcript(chunks: Vec<Chunk>) -> Transcript {
    Transcript::new(
        "flow-test",
        "Flow test",
        TranscriptSource::Generated,
        "en",
        "",
        "",
        chunks,
    )
}

fn assert_limits(result: &FlowResult, fixture: &Fixture) {
    let settings = &fixture.settings;
    let language = &fixture.language;
    assert!(!result.chunks.is_empty());
    for chunk in &result.chunks {
        if chunk.locked {
            continue;
        }
        assert!(
            chunk.words.len() <= settings.max_words_per_caption,
            "chunk {} has {} words",
            chunk.id,
            chunk.words.len()
        );
        let start = chunk.words.first().expect("words").start_ms;
        let end = chunk.words.last().expect("words").end_ms;
        assert!(
            end - start <= settings.max_duration_ms,
            "chunk {} lasts {} ms",
            chunk.id,
            end - start
        );
        if chunk.words.len() > 1 {
            assert!(
                end - start >= settings.min_duration_ms,
                "chunk {} is shorter than the minimum duration",
                chunk.id
            );
        }
        let lines = chunk.lines.as_ref().expect("flow sets lines");
        assert!(lines.len() as u8 <= settings.lines);
        for line in lines {
            let text = line.join(if matches!(language.as_str(), "zh" | "ja" | "th") {
                ""
            } else {
                " "
            });
            let width = display_width(&text);
            if chunk.words.len() > 1 {
                assert!(
                    width <= settings.chars_per_line,
                    "chunk {} line {text:?} is {width} wide",
                    chunk.id
                );
            }
        }
        if let Some(max_cps) = settings.max_cps {
            if chunk.words.len() > 1 && end > start {
                let line_width: usize = lines
                    .iter()
                    .map(|line| {
                        display_width(&line.join(
                            if matches!(language.as_str(), "zh" | "ja" | "th") {
                                ""
                            } else {
                                " "
                            },
                        ))
                    })
                    .sum();
                let cps = line_width as f64 / ((end - start) as f64 / 1000.0);
                assert!(
                    cps <= f64::from(max_cps),
                    "chunk {} is {cps:.1} cps",
                    chunk.id
                );
            }
        }
        assert!(chunk.display_start_ms.unwrap() < chunk.display_end_ms.unwrap());
    }
    transcript(result.chunks.clone())
        .validate()
        .expect("flow output validates");
}

fn input_texts(chunks: &[Chunk]) -> Vec<String> {
    chunks
        .iter()
        .flat_map(|chunk| chunk.words.iter())
        .map(|word| word.text.clone())
        .collect()
}

fn output_texts(result: &FlowResult) -> Vec<String> {
    result
        .chunks
        .iter()
        .flat_map(|chunk| chunk.words.iter())
        .map(|word| word.text.clone())
        .collect()
}

fn assert_pauses_are_honoured(fixture: &Fixture, result: &FlowResult) {
    let starts: std::collections::HashSet<u64> = result
        .chunks
        .iter()
        .filter_map(|chunk| chunk.words.first().map(|word| word.start_ms))
        .collect();
    let input: Vec<&core_captions::Word> = fixture
        .chunks
        .iter()
        .flat_map(|chunk| chunk.words.iter())
        .collect();
    for pair in input.windows(2) {
        let gap = pair[1].start_ms.saturating_sub(pair[0].end_ms);
        if gap >= fixture.settings.pause_ms && gap > 0 {
            assert!(
                starts.contains(&pair[1].start_ms),
                "no caption break at pause {} -> {} ({} ms)",
                pair[0].end_ms,
                pair[1].start_ms,
                gap
            );
        }
    }
}

#[test]
fn hinglish_follows_speech_and_breaks_at_the_pause() {
    let fixture = fixture(include_str!("../../fixtures/flow/hinglish-1.json"));
    let result = run(&fixture);
    assert_limits(&result, &fixture);
    assert_pauses_are_honoured(&fixture, &result);
    assert_eq!(input_texts(&fixture.chunks), output_texts(&result));
}

#[test]
fn hinglish_locked_chunks_survive_the_flow() {
    let fixture = fixture(include_str!("../../fixtures/flow/hinglish-2.json"));
    let result = run(&fixture);
    assert_limits(&result, &fixture);
    let locked = fixture
        .chunks
        .iter()
        .find(|chunk| chunk.id == "locked-1")
        .expect("locked chunk");
    let output = result
        .chunks
        .iter()
        .find(|chunk| chunk.id == "locked-1")
        .expect("locked chunk in output");
    assert_eq!(locked, output);
}

#[test]
fn english_breaks_at_the_pause() {
    let fixture = fixture(include_str!("../../fixtures/flow/english.json"));
    let result = run(&fixture);
    assert_limits(&result, &fixture);
    assert_pauses_are_honoured(&fixture, &result);
    assert_eq!(input_texts(&fixture.chunks), output_texts(&result));
}

#[test]
fn chinese_uses_icu_units() {
    let fixture = fixture(include_str!("../../fixtures/flow/chinese.json"));
    let result = run(&fixture);
    assert_limits(&result, &fixture);
    assert_pauses_are_honoured(&fixture, &result);
    let input: String = input_texts(&fixture.chunks).concat();
    let output: String = output_texts(&result).concat();
    assert_eq!(input, output);
    assert!(
        output_texts(&result).len() > fixture.chunks[0].words.len(),
        "ICU should segment the Chinese words"
    );
}

#[test]
fn thai_uses_icu_units() {
    let fixture = fixture(include_str!("../../fixtures/flow/thai.json"));
    let result = run(&fixture);
    assert_limits(&result, &fixture);
    assert_pauses_are_honoured(&fixture, &result);
    let input: String = input_texts(&fixture.chunks).concat();
    let output: String = output_texts(&result).concat();
    assert_eq!(input, output);
    assert!(
        output_texts(&result).len() > fixture.chunks[0].words.len(),
        "ICU should segment the Thai words"
    );
}

#[test]
fn hindi_breaks_at_the_pause() {
    let fixture = fixture(include_str!("../../fixtures/flow/hindi.json"));
    let result = run(&fixture);
    assert_limits(&result, &fixture);
    assert_pauses_are_honoured(&fixture, &result);
    assert_eq!(input_texts(&fixture.chunks), output_texts(&result));
}

#[test]
fn arabic_breaks_at_the_pause() {
    let fixture = fixture(include_str!("../../fixtures/flow/arabic.json"));
    let result = run(&fixture);
    assert_limits(&result, &fixture);
    assert_pauses_are_honoured(&fixture, &result);
    assert_eq!(input_texts(&fixture.chunks), output_texts(&result));
}

#[test]
fn strict_mode_never_splits_a_unit() {
    let fixture = fixture(include_str!("../../fixtures/flow/english.json"));
    let mut settings = fixture.settings.clone();
    settings.style = FlowStyle::StrictChars;
    settings.chars_per_line = 12;
    settings.max_words_per_caption = 8;
    let result = flow(
        &fixture.chunks,
        &fixture.language,
        &settings,
        &rules(&fixture.language),
    )
    .expect("strict flow");
    transcript(result.chunks.clone())
        .validate()
        .expect("strict output validates");
    let input: Vec<String> = input_texts(&fixture.chunks);
    let output: Vec<String> = result
        .chunks
        .iter()
        .flat_map(|chunk| chunk.words.iter())
        .map(|word| word.text.clone())
        .collect();
    assert_eq!(input, output);
    for chunk in &result.chunks {
        for line in chunk.lines.as_ref().expect("lines") {
            if chunk.words.len() > 1 {
                assert!(display_width(&line.join(" ")) <= settings.chars_per_line);
            }
        }
    }
}

#[test]
fn hand_edited_chunks_survive_a_reflow() {
    let mut editor = Editor::new(common::sample()).expect("editor");
    editor.edit_word_text("c2", 0, "edited").expect("edit");
    let edited = editor.transcript().chunks[1].clone();
    assert!(edited.locked);
    let settings = FlowSettings {
        style: FlowStyle::FollowSpeech,
        chars_per_line: 40,
        lines: 2,
        line_gap_pct: 12.0,
        min_gap_between_captions_ms: 80,
        max_words_per_caption: 5,
        max_duration_ms: 3_500,
        pause_ms: 200,
        max_cps: None,
        min_duration_ms: 100,
    };
    let result = flow(&editor.transcript().chunks, "en", &settings, &rules("en")).expect("flow");
    assert!(
        result.chunks.iter().any(|chunk| chunk == &edited),
        "the edited chunk was not copied exactly"
    );
}

#[test]
fn the_flow_is_deterministic() {
    let fixture = fixture(include_str!("../../fixtures/flow/hinglish-1.json"));
    let first = run(&fixture);
    let second = run(&fixture);
    assert_eq!(first, second);
    assert_eq!(first.line_gap_pct, 12.0);
    assert_eq!(first.min_gap_between_captions_ms, 80);
}

#[test]
fn the_minimum_gap_never_hides_the_last_word() {
    let words = vec![
        core_captions::Word::new("a", 0, 100, false),
        core_captions::Word::new("b", 100, 200, false),
        core_captions::Word::new("c", 290, 300, false),
        core_captions::Word::new("d", 300, 400, false),
    ];
    let chunk = Chunk::new("c1", words);
    let settings = FlowSettings {
        style: FlowStyle::FollowSpeech,
        chars_per_line: 40,
        lines: 2,
        line_gap_pct: 12.0,
        min_gap_between_captions_ms: 80,
        max_words_per_caption: 3,
        max_duration_ms: 3_500,
        pause_ms: 200,
        max_cps: None,
        min_duration_ms: 100,
    };
    let result = flow(&[chunk], "en", &settings, &rules("en")).expect("flow");
    for chunk in &result.chunks {
        assert!(
            chunk.display_end_ms.unwrap() >= chunk.words.last().unwrap().start_ms,
            "chunk {} hides its last word",
            chunk.id
        );
    }
}

#[test]
fn the_minimum_gap_does_not_modify_a_locked_chunk() {
    let mut locked = Chunk::new(
        "locked",
        vec![core_captions::Word::new("locked", 0, 100, false)],
    );
    locked.locked = true;
    locked.display_start_ms = Some(0);
    locked.display_end_ms = Some(100);
    let unlocked = Chunk::new(
        "free",
        vec![core_captions::Word::new("free", 300, 400, false)],
    );
    let settings = FlowSettings {
        style: FlowStyle::FollowSpeech,
        chars_per_line: 40,
        lines: 2,
        line_gap_pct: 12.0,
        min_gap_between_captions_ms: 80,
        max_words_per_caption: 3,
        max_duration_ms: 3_500,
        pause_ms: 200,
        max_cps: None,
        min_duration_ms: 100,
    };
    let result = flow(&[locked, unlocked], "en", &settings, &rules("en")).expect("flow");
    let locked = result
        .chunks
        .iter()
        .find(|chunk| chunk.id == "locked")
        .expect("locked");
    assert_eq!(locked.display_end_ms, Some(100));
}

#[test]
fn a_gap_that_cannot_be_made_without_hiding_a_word_is_skipped() {
    let words = vec![
        core_captions::Word::new("a", 0, 50, false),
        core_captions::Word::new("b", 60, 160, false),
    ];
    let chunk = Chunk::new("c1", words);
    let settings = FlowSettings {
        style: FlowStyle::FollowSpeech,
        chars_per_line: 40,
        lines: 2,
        line_gap_pct: 12.0,
        min_gap_between_captions_ms: 80,
        max_words_per_caption: 1,
        max_duration_ms: 3_500,
        pause_ms: 200,
        max_cps: None,
        min_duration_ms: 10,
    };
    let result = flow(&[chunk], "en", &settings, &rules("en")).expect("flow");
    assert_eq!(result.chunks.len(), 2);
    // The first caption is only 50 ms long; pulling it back to create the
    // gap would remove its only word, so the natural span is kept.
    assert_eq!(result.chunks[0].display_end_ms, Some(50));
}

#[test]
fn a_single_word_extends_its_display_time_for_minimum_and_cps() {
    let chunk = Chunk::new(
        "c1",
        vec![core_captions::Word::new("abcdefghijklmn", 0, 50, false)],
    );
    let settings = FlowSettings {
        style: FlowStyle::FollowSpeech,
        chars_per_line: 40,
        lines: 2,
        line_gap_pct: 12.0,
        min_gap_between_captions_ms: 0,
        max_words_per_caption: 5,
        max_duration_ms: 5_000,
        pause_ms: 200,
        max_cps: Some(5.0),
        min_duration_ms: 300,
    };
    let result = flow(&[chunk], "en", &settings, &rules("en")).expect("flow");
    assert_eq!(result.chunks.len(), 1);
    let chunk = &result.chunks[0];
    let duration = chunk.display_end_ms.unwrap() - chunk.display_start_ms.unwrap();
    assert_eq!(duration, 2_800);
    assert!(duration >= settings.min_duration_ms);
}

#[test]
fn arabic_punctuation_scores_a_break_without_a_pause() {
    let words = vec![
        core_captions::Word::new("اليوم؟", 0, 300, false),
        core_captions::Word::new("ذهبنا", 320, 600, false),
        core_captions::Word::new("إلى", 620, 750, false),
        core_captions::Word::new("البيت", 770, 1100, false),
    ];
    let chunk = Chunk::new("c1", words);
    let settings = FlowSettings {
        style: FlowStyle::FollowSpeech,
        chars_per_line: 28,
        lines: 2,
        line_gap_pct: 12.0,
        min_gap_between_captions_ms: 0,
        max_words_per_caption: 5,
        max_duration_ms: 3_500,
        pause_ms: 200,
        max_cps: None,
        min_duration_ms: 100,
    };
    let result = flow(&[chunk], "ar", &settings, &rules("ar")).expect("flow");
    assert!(
        result
            .chunks
            .iter()
            .any(|chunk| chunk.words.first().map(|word| word.text.as_str()) == Some("ذهبنا")),
        "the Arabic question mark did not score a break"
    );
}

#[test]
fn two_line_breaks_respect_the_dependent_word_rules() {
    let texts = ["I", "went", "to", "the", "park"];
    let words: Vec<core_captions::Word> = texts
        .iter()
        .enumerate()
        .map(|(index, text)| {
            core_captions::Word::new(*text, index as u64 * 220, index as u64 * 220 + 200, false)
        })
        .collect();
    let chunk = Chunk::new("c1", words);
    let settings = FlowSettings {
        style: FlowStyle::FollowSpeech,
        chars_per_line: 9,
        lines: 2,
        line_gap_pct: 12.0,
        min_gap_between_captions_ms: 0,
        max_words_per_caption: 5,
        max_duration_ms: 3_500,
        pause_ms: 200,
        max_cps: None,
        min_duration_ms: 100,
    };
    let result = flow(&[chunk], "en", &settings, &rules("en")).expect("flow");
    let rules = rules("en");
    for chunk in &result.chunks {
        if let Some(lines) = &chunk.lines {
            if lines.len() == 2 {
                for line in lines {
                    let text = line.join(" ");
                    let last = text.split_whitespace().last().unwrap_or("");
                    assert!(
                        !rules.blocks_line_end(last),
                        "two-line chunk {} ends a line on {last:?}",
                        chunk.id
                    );
                }
            }
        }
    }
}

#[test]
fn strict_mode_breaks_at_a_forced_pause() {
    let words = vec![
        core_captions::Word::new("a", 0, 300, false),
        core_captions::Word::new("b", 320, 600, false),
        core_captions::Word::new("c", 2600, 2900, false),
    ];
    let chunk = Chunk::new("c1", words);
    let mut settings = FlowSettings {
        style: FlowStyle::StrictChars,
        chars_per_line: 40,
        lines: 2,
        line_gap_pct: 12.0,
        min_gap_between_captions_ms: 0,
        max_words_per_caption: 5,
        max_duration_ms: 3_500,
        pause_ms: 200,
        max_cps: None,
        min_duration_ms: 100,
    };
    settings.style = FlowStyle::StrictChars;
    let result = flow(&[chunk], "en", &settings, &rules("en")).expect("flow");
    assert!(result
        .chunks
        .iter()
        .any(|chunk| { chunk.words.first().map(|word| word.start_ms) == Some(2600) }));
}

#[test]
fn cps_and_min_duration_are_hard_limits() {
    let words: Vec<core_captions::Word> = (0..4)
        .map(|index| {
            core_captions::Word::new(format!("w{index}"), index * 120, index * 120 + 100, false)
        })
        .collect();
    let chunk = Chunk::new("c1", words);
    let settings = FlowSettings {
        style: FlowStyle::FollowSpeech,
        chars_per_line: 40,
        lines: 2,
        line_gap_pct: 12.0,
        min_gap_between_captions_ms: 0,
        max_words_per_caption: 4,
        max_duration_ms: 3_500,
        pause_ms: 200,
        max_cps: Some(5.0),
        min_duration_ms: 300,
    };
    let result = flow(&[chunk], "en", &settings, &rules("en")).expect("flow");
    for chunk in &result.chunks {
        if chunk.words.len() > 1 {
            let duration =
                chunk.words.last().unwrap().end_ms - chunk.words.first().unwrap().start_ms;
            assert!(duration >= settings.min_duration_ms);
            let width: usize = chunk
                .lines
                .as_ref()
                .unwrap()
                .iter()
                .map(|line| display_width(&line.join(" ")))
                .sum();
            let cps = width as f64 / (duration as f64 / 1000.0);
            assert!(cps <= 5.0, "cps {cps}");
        }
    }
}

#[test]
fn srt_export_uses_the_display_gap() {
    let words: Vec<core_captions::Word> = (0..6)
        .map(|index| {
            core_captions::Word::new(format!("w{index}"), index * 100, index * 100 + 100, false)
        })
        .collect();
    let chunk = Chunk::new("c1", words);
    let settings = FlowSettings {
        style: FlowStyle::FollowSpeech,
        chars_per_line: 40,
        lines: 2,
        line_gap_pct: 12.0,
        min_gap_between_captions_ms: 80,
        max_words_per_caption: 3,
        max_duration_ms: 3_500,
        pause_ms: 200,
        max_cps: None,
        min_duration_ms: 100,
    };
    let result = flow(&[chunk], "en", &settings, &rules("en")).expect("flow");
    let srt = core_captions::write_srt(&transcript(result.chunks)).expect("write");
    let parsed = core_captions::parse_srt(srt.as_bytes()).expect("parse");
    assert!(parsed.len() >= 2);
    assert!(
        parsed[1].start_ms().unwrap() - parsed[0].end_ms().unwrap() >= 80,
        "exported cue gap is too small"
    );
}

#[test]
fn the_minimum_gap_is_applied_to_display_times() {
    let words: Vec<core_captions::Word> = (0..6)
        .map(|index| {
            core_captions::Word::new(format!("w{index}"), index * 100, index * 100 + 100, false)
        })
        .collect();
    let chunk = Chunk::new("c1", words);
    let settings = FlowSettings {
        style: FlowStyle::FollowSpeech,
        chars_per_line: 40,
        lines: 2,
        line_gap_pct: 12.0,
        min_gap_between_captions_ms: 80,
        max_words_per_caption: 3,
        max_duration_ms: 3_500,
        pause_ms: 200,
        max_cps: None,
        min_duration_ms: 100,
    };
    let result = flow(&[chunk], "en", &settings, &rules("en")).expect("flow");
    assert!(result.chunks.len() >= 2);
    let first = &result.chunks[0];
    let second = &result.chunks[1];
    assert_eq!(
        first.display_end_ms,
        Some(second.display_start_ms.unwrap() - 80)
    );
    assert!(second.display_start_ms.unwrap() - first.display_end_ms.unwrap() >= 80);
}

#[test]
fn all_break_rule_files_load_and_hinglish_has_the_postpositions() {
    for (language, text) in [
        (
            "default",
            include_str!("../../../assets/breakrules/default.json"),
        ),
        (
            "hinglish",
            include_str!("../../../assets/breakrules/hinglish.json"),
        ),
        ("en", include_str!("../../../assets/breakrules/en.json")),
        ("zh", include_str!("../../../assets/breakrules/zh.json")),
        ("th", include_str!("../../../assets/breakrules/th.json")),
        ("hi", include_str!("../../../assets/breakrules/hi.json")),
        ("ar", include_str!("../../../assets/breakrules/ar.json")),
    ] {
        let rules = BreakRules::from_json(text).expect("rules");
        assert_eq!(rules.language, language);
    }
    let hinglish = rules("hinglish");
    for word in ["ke", "ki", "ka", "ko", "se", "mein", "par", "ne"] {
        assert!(hinglish.blocks_line_end(word), "{word} must not end a line");
        assert!(
            hinglish.blocks_line_start(word),
            "{word} must not start a line"
        );
    }
}

#[test]
fn boundary_f1_matches_with_tolerance() {
    assert_eq!(boundary_f1(&[], &[], 100), 1.0);
    assert_eq!(boundary_f1(&[100], &[], 100), 0.0);
    assert_eq!(boundary_f1(&[], &[100], 100), 0.0);
    assert_eq!(boundary_f1(&[100, 200], &[100, 200], 0), 1.0);
    assert_eq!(boundary_f1(&[105, 220], &[100, 200], 10), 0.5);
    assert!((boundary_f1(&[105], &[100], 10) - 1.0).abs() < 1e-9);
    assert!((boundary_f1(&[100, 200], &[100, 300], 50) - 0.5).abs() < 1e-9);
}

#[test]
fn speech_weight_is_positive_for_words_only() {
    assert!(core_captions::speech_weight("hello") >= 1.0);
    assert!(core_captions::speech_weight("नमस्ते") >= 1.0);
    assert!(core_captions::speech_weight("你好") >= 1.0);
    assert_eq!(core_captions::speech_weight("."), 0.0);
}

#[test]
fn speech_weight_counts_each_script() {
    assert_eq!(core_captions::speech_weight("hello"), 2.0);
    assert_eq!(core_captions::speech_weight("beautiful"), 3.0);
    assert_eq!(core_captions::speech_weight("hai"), 1.0);
    assert_eq!(core_captions::speech_weight("你好"), 2.0);
    assert_eq!(core_captions::speech_weight("क्ष"), 1.0);
    assert_eq!(core_captions::speech_weight("اليوم"), 5.0);
}

#[test]
fn display_width_counts_columns_not_bytes() {
    assert_eq!(display_width("abc"), 3);
    assert_eq!(display_width("你好"), 4);
    assert_eq!(display_width("a\u{0301}"), 1);
    assert!(display_width("你好") < "你好".len());
}

#[test]
fn flow_defaults_match_the_ux_spec() {
    let defaults = FlowSettings::default();
    assert_eq!(defaults.max_words_per_caption, 5);
    assert_eq!(defaults.max_duration_ms, 3_500);
    assert_eq!(defaults.pause_ms, 200);
    assert_eq!(defaults.line_gap_pct, 12.0);
    assert_eq!(defaults.min_gap_between_captions_ms, 80);
    assert_eq!(defaults.chars_per_line, 40);
}

#[test]
fn settings_for_aspect_choose_the_named_widths() {
    assert_eq!(
        FlowSettings::for_aspect(1080, 1920).chars_per_line,
        core_captions::CHARS_PER_LINE_9_16
    );
    assert_eq!(
        FlowSettings::for_aspect(1080, 1080).chars_per_line,
        core_captions::CHARS_PER_LINE_1_1
    );
    assert_eq!(
        FlowSettings::for_aspect(1920, 1080).chars_per_line,
        core_captions::CHARS_PER_LINE_16_9
    );
}

proptest! {
    #[test]
    fn random_word_streams_respect_every_limit(
        gaps in prop::collection::vec(0u64..500, 1..60),
        chars in 10usize..40,
        lines in 1u8..=2,
        max_words in 1usize..7,
        pause in 0u64..400,
    ) {
        let mut words = Vec::new();
        let mut time = 0_u64;
        for (index, gap) in gaps.iter().enumerate() {
            words.push(core_captions::Word::new(
                format!("w{index}"),
                time,
                time + 150,
                false,
            ));
            time += 150 + gap;
        }
        let chunk = Chunk::new("c1", words);
        let settings = FlowSettings {
            style: FlowStyle::FollowSpeech,
            chars_per_line: chars,
            lines,
            line_gap_pct: 12.0,
            min_gap_between_captions_ms: 40,
            max_words_per_caption: max_words,
            max_duration_ms: 4_000,
            pause_ms: pause,
            max_cps: Some(40.0),
            min_duration_ms: 100,
        };
        let result = flow(std::slice::from_ref(&chunk), "en", &settings, &rules("en")).expect("flow");
        transcript(result.chunks.clone()).validate().expect("valid output");
        prop_assert!(!result.chunks.is_empty());
        let input: Vec<String> = chunk.words.iter().map(|word| word.text.clone()).collect();
        let output: Vec<String> = result.chunks.iter().flat_map(|chunk| chunk.words.iter()).map(|word| word.text.clone()).collect();
        prop_assert_eq!(input, output);
        for chunk in &result.chunks {
            prop_assert!(chunk.words.len() <= max_words);
            let start = chunk.words.first().unwrap().start_ms;
            let end = chunk.words.last().unwrap().end_ms;
            prop_assert!(end - start <= settings.max_duration_ms);
            for line in chunk.lines.as_ref().unwrap() {
                let text = line.join(" ");
                if chunk.words.len() > 1 {
                    prop_assert!(display_width(&text) <= chars);
                }
            }
        }
        if pause > 0 {
            let starts: std::collections::HashSet<u64> = result
                .chunks
                .iter()
                .filter_map(|chunk| chunk.words.first().map(|word| word.start_ms))
                .collect();
            for pair in chunk.words.windows(2) {
                let gap = pair[1].start_ms.saturating_sub(pair[0].end_ms);
                if gap >= pause.saturating_mul(2) {
                    prop_assert!(starts.contains(&pair[1].start_ms));
                }
            }
        }
        let again = flow(&[chunk], "en", &settings, &rules("en")).expect("flow");
        prop_assert_eq!(result, again);
    }
}

#[test]
fn aspect_defaults_cover_landscape_square_and_portrait() {
    use core_captions::FlowSettings;
    assert_eq!(FlowSettings::for_aspect(1920, 1080).chars_per_line, 40);
    assert_eq!(FlowSettings::for_aspect(1080, 1080).chars_per_line, 28);
    assert_eq!(FlowSettings::for_aspect(1080, 1920).chars_per_line, 22);
}

//! Tests for the real transcription path and its helpers.

use super::*;

use std::ops::Range;
use std::time::Instant;

use core_captions::Word;
use core_stt::{Segment, Token, WindowResult};
struct FakeDetector;

#[allow(clippy::single_range_in_vec_init)]
impl SpeechDetector for FakeDetector {
    fn speech(&self, pcm: &[f32]) -> core_audio::Result<Vec<Range<usize>>> {
        Ok(vec![0..pcm.len()])
    }
}

struct FakeEngine;

impl SttEngine for FakeEngine {
    fn id(&self) -> &str {
        "fake"
    }

    fn languages(&self) -> &[LangCode] {
        &[]
    }

    fn transcribe_window(
        &self,
        _pcm: &[f32],
        _options: &DecodeOpts,
    ) -> core_stt::Result<WindowResult> {
        Ok(WindowResult {
            segments: vec![Segment {
                start_ms: 0,
                end_ms: 900,
                text: "aaj hum".to_string(),
                no_speech_probability: None,
                tokens: vec![
                    Token {
                        text: " aaj".to_string(),
                        start_ms: 0,
                        end_ms: 400,
                        probability: 0.9,
                        id: 1,
                    },
                    Token {
                        text: " hum".to_string(),
                        start_ms: 450,
                        end_ms: 900,
                        probability: 0.9,
                        id: 2,
                    },
                ],
            }],
            language: Some(LangCode::new("hinglish")),
            duration_ms: 900,
        })
    }
}

fn sample_request() -> TranscribeRequest {
    TranscribeRequest {
        audio_path: "audio.wav".to_string(),
        clips: Vec::new(),
        range: None,
        language: "hinglish".to_string(),
        pack_id: "hinglish".to_string(),
        sequence_id: "seq".to_string(),
        sequence_name: "Episode".to_string(),
        job_id: "job-1".to_string(),
        created_at: "2026-12-09T00:00:00Z".to_string(),
    }
}

fn options(pack: &SttPack) -> TranscribeOptions {
    let mut options = TranscribeOptions::for_pack(pack);
    options.transcript_id = "transcript-1".to_string();
    options.transcript_name = "Episode captions".to_string();
    options.created_at = "2026-12-09T00:00:00Z".to_string();
    options
}

#[test]
fn selects_the_shipped_packs_and_rejects_mismatches() {
    assert_eq!(
        pack_for("hinglish", "hinglish").expect("hinglish").id,
        "hinglish"
    );
    assert_eq!(pack_for("global", "en").expect("global").id, "global");
    assert!(pack_for("global", "auto").expect("auto").language.is_none());
    assert_eq!(
        pack_for("hinglish", "hi").expect_err("mismatch").code,
        "language_pack_mismatch"
    );
    assert_eq!(
        pack_for("indic", "hi").expect_err("unsupported").code,
        "pack_unsupported"
    );
}

#[test]
fn break_rules_load_for_hinglish_and_fall_back() {
    let hinglish = break_rules_for("hinglish").expect("hinglish");
    assert!(hinglish.not_line_end.iter().any(|word| word == "ke"));
    let unknown = break_rules_for("xx").expect("default");
    assert_eq!(unknown.language, "default");
    let auto = break_rules_for("auto").expect("auto");
    assert_eq!(auto.language, "default");
}

#[test]
fn progress_stages_map_to_ui_names() {
    let base = TranscribeProgress {
        stage: TranscribeStage::Analyzing,
        percent: 5,
        done_windows: 0,
        total_windows: 0,
        eta_ms: None,
    };
    assert_eq!(progress_info(&base).stage, "analysing");
    let decoding = TranscribeProgress {
        stage: TranscribeStage::Decoding,
        percent: 40,
        done_windows: 2,
        total_windows: 5,
        eta_ms: Some(1200),
    };
    let info = progress_info(&decoding);
    assert_eq!(info.stage, "decoding");
    assert_eq!(info.eta_ms, Some(1200));
    assert_eq!(info.detail.as_deref(), Some("2 of 5 windows"));
    let flowing = TranscribeProgress {
        stage: TranscribeStage::Flowing,
        ..decoding.clone()
    };
    assert_eq!(progress_info(&flowing).stage, "chunking");
    let done = TranscribeProgress {
        stage: TranscribeStage::Done,
        ..decoding
    };
    assert_eq!(progress_info(&done).stage, "done");
}

#[test]
fn the_pipeline_wrapper_produces_a_valid_transcript_and_progress() {
    let pcm = vec![0.05_f32; 16_000];
    let pack = SttPack::hinglish();
    let options = options(&pack);
    let mut events = Vec::new();
    let result = transcribe_audio(
        &FakeEngine,
        &FakeDetector,
        &pcm,
        &pack,
        &options,
        &mut |event| events.push(event),
        || false,
    )
    .expect("transcribe");
    assert!(result.transcript.validate().is_ok());
    assert_eq!(result.transcript.chunks.len(), 1);
    let words: Vec<&Word> = result.transcript.chunks[0].words.iter().collect();
    assert_eq!(words.len(), 2);
    assert_eq!(result.transcript.chunks[0].words[1].text, "hum");
    assert!(events.iter().any(|event| event.stage == "analysing"));
    assert!(events.iter().any(|event| event.stage == "decoding"));
    assert_eq!(events.last().expect("last").stage, "done");
    assert_eq!(events.last().expect("last").percent, 100);
}

#[test]
fn cancellation_is_reported_with_its_own_code() {
    let pcm = vec![0.05_f32; 16_000];
    let pack = SttPack::hinglish();
    let options = options(&pack);
    let error = transcribe_audio(
        &FakeEngine,
        &FakeDetector,
        &pcm,
        &pack,
        &options,
        &mut |_| {},
        || true,
    )
    .expect_err("cancelled");
    assert_eq!(error.code, "transcribe_cancelled");
}

#[test]
fn a_missing_pack_stops_before_the_audio_is_decoded() {
    let dir = std::env::temp_dir().join(format!(
        "svaraflow-missing-pack-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));
    let store = TranscriptStore::new(dir.join("transcripts"));
    let request = TranscribeRequest {
        audio_path: "this-audio-does-not-exist.wav".to_string(),
        ..sample_request()
    };
    let mut events = Vec::new();
    let error = transcribe_job(
        &request,
        &dir,
        &store,
        Backend::Cpu,
        None,
        &mut |event| events.push(event),
        &AtomicBool::new(false),
    )
    .expect_err("missing pack");
    assert_eq!(error.code, "pack_missing");
    assert!(!events.is_empty());
    assert!(events.iter().all(|event| event.job_id == "job-1"));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn auto_detected_language_reflows_with_its_own_break_rules() {
    let mut transcript = core_captions::Transcript::new(
        "t1",
        "Detected",
        core_captions::TranscriptSource::Generated,
        "en",
        "global",
        "2026-12-09T00:00:00Z",
        vec![core_captions::Chunk::new(
            "c1",
            vec![
                core_captions::Word::new("hola", 0, 300, false),
                core_captions::Word::new("mundo.", 320, 600, false),
            ],
        )],
    );
    assert!(apply_detected_language(&mut transcript, "auto", false, Some("es")).expect("reflow"));
    assert_eq!(transcript.language, "es");
    assert!(!transcript.chunks.is_empty());
    assert!(
        !apply_detected_language(&mut transcript, "auto", false, Some("es"))
            .expect("same language")
    );
    assert!(
        !apply_detected_language(&mut transcript, "hinglish", false, Some("es"))
            .expect("explicit language")
    );
}

#[test]
#[ignore = "needs the private data folder with the real Apex Q8 model, Silero v6 and the 48 s clip"]
fn transcribes_the_48_second_clip_with_the_real_pack() {
    let data = crate::models::data_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")));
    let audio = data.join("audio/test-48s-m.wav");
    assert!(audio.is_file(), "missing {}", audio.display());
    let models = data.join("models");
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "svaraflow-transcribe-{}-{unique}",
        std::process::id()
    ));
    let store = TranscriptStore::new(dir.clone());
    let request = TranscribeRequest {
        audio_path: audio.display().to_string(),
        sequence_id: "author-48s".to_string(),
        sequence_name: "48 second clip".to_string(),
        job_id: "local-48s".to_string(),
        ..sample_request()
    };
    let started = Instant::now();
    let outcome = transcribe_job(
        &request,
        &models,
        &store,
        Backend::Auto,
        None,
        &mut |event| {
            if event.stage == "done" {
                eprintln!(
                    "transcribe: reached done at {} ms",
                    started.elapsed().as_millis()
                );
            }
        },
        &AtomicBool::new(false),
    )
    .expect("transcribe the 48 s clip");
    let elapsed = started.elapsed().as_millis();
    eprintln!(
        "transcribe: 48 s clip in {elapsed} ms, backend {:?}, {} windows, {} words",
        outcome.backend,
        outcome.windows,
        outcome
            .transcript
            .chunks
            .iter()
            .map(|chunk| chunk.words.len())
            .sum::<usize>()
    );
    assert!(outcome.transcript.validate().is_ok());
    assert!(!outcome.transcript.chunks.is_empty());
    assert_eq!(store.list("author-48s").transcripts.len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn caption_pcm_mixes_two_trimmed_clips_and_reports_the_scope_offset() {
    let dir = std::env::temp_dir().join(format!(
        "svaraflow-caption-pcm-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let first = dir.join("first.wav");
    let second = dir.join("second.wav");
    let tone = |frequency: f32| -> Vec<u8> {
        let samples: Vec<f32> = (0..16_000)
            .map(|index| {
                (index as f32 * frequency * 2.0 * std::f32::consts::PI / 16_000.0).sin() * 0.2
            })
            .collect();
        crate::playback::wav_bytes(&samples, 16_000)
    };
    std::fs::write(&first, tone(440.0)).expect("first");
    std::fs::write(&second, tone(660.0)).expect("second");
    let clips = vec![
        core_audio::ClipSpec {
            path: first,
            src_in_ms: 100,
            src_out_ms: 600,
            timeline_start_ms: 5_000,
            speed: 1.0,
            enabled: true,
            gain_db: 0.0,
        },
        core_audio::ClipSpec {
            path: second,
            src_in_ms: 200,
            src_out_ms: 700,
            timeline_start_ms: 6_000,
            speed: 1.0,
            enabled: true,
            gain_db: -3.0,
        },
    ];
    let range = core_audio::Range {
        start_ms: 5_000,
        end_ms: 7_000,
    };
    let (pcm, offset) = caption_pcm("", &clips, Some(range)).expect("mix");
    assert_eq!(offset, 5_000);
    let direct = core_audio::mix(&clips, range).expect("direct").samples;
    assert_eq!(pcm, direct);
    assert_eq!(pcm.len(), 32_000);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn offset_transcript_shifts_words_and_display_times() {
    let mut chunk = core_captions::Chunk::new(
        "c1",
        vec![
            Word::new("hello", 0, 400, false),
            Word::new("world", 450, 900, false),
        ],
    );
    chunk.display_start_ms = Some(0);
    chunk.display_end_ms = Some(900);
    let mut transcript = core_captions::Transcript::new(
        "t1",
        "Take",
        core_captions::TranscriptSource::Generated,
        "hinglish",
        "hinglish",
        "2026-12-09T00:00:00Z",
        vec![chunk],
    );
    offset_transcript(&mut transcript, 5_000);
    assert_eq!(transcript.chunks[0].words[0].start_ms, 5_000);
    assert_eq!(transcript.chunks[0].words[1].end_ms, 5_900);
    assert_eq!(transcript.chunks[0].display_start_ms, Some(5_000));
    assert_eq!(transcript.chunks[0].display_end_ms, Some(5_900));
    transcript.validate().expect("shifted transcript is valid");
}

#[test]
fn break_rules_are_resolved_in_rust_for_every_script() {
    for language in ["hinglish", "hi", "en", "ar", "th", "zh"] {
        let rules = break_rules_for(language).expect(language);
        assert!(!rules.language.is_empty(), "{language}");
    }
    let unknown = break_rules_for("ke").expect("default rules");
    assert!(!unknown.language.is_empty());
    let hindi = break_rules_for("hi").expect("hindi");
    let hinglish = break_rules_for("hinglish").expect("hinglish");
    assert_ne!(hindi.language, hinglish.language);
}

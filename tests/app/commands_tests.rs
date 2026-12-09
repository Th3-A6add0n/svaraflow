//! Tests for the command cache path and waveform budget.

use super::*;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn temp_dir(name: &str) -> PathBuf {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "svaraflow-commands-{name}-{}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn write_tone(path: &std::path::Path, frequency: f32, seconds: u32) {
    let samples: Vec<f32> = (0..16_000 * seconds)
        .map(|index| (index as f32 * frequency * 2.0 * std::f32::consts::PI / 16_000.0).sin() * 0.2)
        .collect();
    std::fs::write(path, crate::playback::wav_bytes(&samples, 16_000)).expect("wav");
}

fn clip(path: &std::path::Path, src_in: u64, src_out: u64, timeline: u64) -> core_audio::ClipSpec {
    core_audio::ClipSpec {
        path: path.to_path_buf(),
        src_in_ms: src_in,
        src_out_ms: src_out,
        timeline_start_ms: timeline,
        speed: 1.0,
        enabled: true,
        gain_db: 0.0,
    }
}

#[test]
fn the_cached_mix_matches_the_independent_core_mix_for_two_trimmed_clips() {
    let dir = temp_dir("mix");
    let first = dir.join("first.wav");
    let second = dir.join("second.wav");
    write_tone(&first, 440.0, 2);
    write_tone(&second, 660.0, 2);
    let clips = vec![
        clip(&first, 100, 600, 5_000),
        clip(&second, 200, 700, 6_000),
    ];
    let range = core_audio::Range {
        start_ms: 5_000,
        end_ms: 7_000,
    };
    let pcm_cache = Mutex::new(HashMap::new());
    let mix_cache = Mutex::new(HashMap::new());
    let cached = mix_cached(&clips, range, &pcm_cache, &mix_cache).expect("cached");
    let direct = core_audio::mix(&clips, range).expect("direct").samples;
    assert_eq!(cached.as_ref(), &direct);
    assert_eq!(cached.len(), 32_000);
    assert_eq!(pcm_cache.lock().expect("cache").len(), 2);
    assert_eq!(mix_cache.lock().expect("cache").len(), 1);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_cache_hit_does_not_decode_a_replaced_file_with_the_old_metadata() {
    let dir = temp_dir("hit");
    let source = dir.join("tone.wav");
    write_tone(&source, 440.0, 1);
    let metadata = std::fs::metadata(&source).expect("metadata");
    let modified = metadata.modified().expect("modified");
    let clips = vec![clip(&source, 0, 1000, 0)];
    let range = core_audio::Range {
        start_ms: 0,
        end_ms: 1000,
    };
    let pcm_cache = Mutex::new(HashMap::new());
    let mix_cache = Mutex::new(HashMap::new());
    let first = mix_cached(&clips, range, &pcm_cache, &mix_cache).expect("first mix");
    // Replace the body with invalid media of the same size and restore the
    // modification time: the metadata key is unchanged, so the decode must
    // come from the cache, not from the corrupt file.
    let bytes = vec![0_u8; metadata.len() as usize];
    std::fs::write(&source, &bytes).expect("corrupt");
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&source)
        .expect("open");
    file.set_times(std::fs::FileTimes::new().set_modified(modified))
        .expect("set times");
    let second = mix_cached(&clips, range, &pcm_cache, &mix_cache).expect("cached mix");
    assert_eq!(first, second);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_new_mtime_invalidates_the_mix_key() {
    let dir = temp_dir("changed");
    let source = dir.join("tone.wav");
    write_tone(&source, 440.0, 1);
    let clips = vec![clip(&source, 0, 1000, 0)];
    let range = core_audio::Range {
        start_ms: 0,
        end_ms: 1000,
    };
    let pcm_cache = Mutex::new(HashMap::new());
    let mix_cache = Mutex::new(HashMap::new());
    let first = mix_cached(&clips, range, &pcm_cache, &mix_cache).expect("first mix");
    write_tone(&source, 880.0, 1);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&source)
        .expect("open");
    let bumped = SystemTime::now() + Duration::from_secs(2);
    file.set_times(std::fs::FileTimes::new().set_modified(bumped))
        .expect("set times");
    let second = mix_cached(&clips, range, &pcm_cache, &mix_cache).expect("second mix");
    assert_ne!(first, second);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_peak_window_keeps_the_waveform_budget() {
    let day = 24 * 60 * 60 * 1000_u64;
    let window = peak_window_ms(day, 20);
    assert!(window > 200, "long audio needs a wider window");
    assert!((day / u64::from(window)) <= 200_000);
    assert_eq!(peak_window_ms(90_000, 20), 20);
    assert_eq!(peak_window_ms(0, 5), 5);
}

#[test]
fn waveform_data_caps_a_long_frame_series() {
    let day_ms = 24 * 60 * 60 * 1000_u64;
    let window = peak_window_ms(day_ms, 5);
    assert!(window >= 400);
    assert!(day_ms.div_ceil(u64::from(window)) <= 200_000);
}

#[test]
fn a_malformed_srt_reports_the_parser_line() {
    let error = core_captions::transcript_from_srt(
        "t1".to_string(),
        "Broken".to_string(),
        "2026-12-09T00:00:00Z".to_string(),
        b"1\nnot a timestamp\nHello\n",
    )
    .expect_err("malformed");
    let app = srt_error(error);
    assert_eq!(app.code, "srt_invalid");
    assert!(app.message.contains("line 1"), "{}", app.message);
}

#[test]
fn flow_rejects_an_invalid_transcript_before_running() {
    let mut transcript = core_captions::Transcript::new(
        "t1",
        "Broken",
        core_captions::TranscriptSource::Generated,
        "hinglish",
        "hinglish",
        "2026-12-09T00:00:00Z",
        vec![core_captions::Chunk::new(
            "c1",
            vec![core_captions::Word::new("overlap", 500, 400, false)],
        )],
    );
    transcript.chunks[0].words[0].end_ms = 400;
    let error = flow_transcript(
        transcript,
        "hinglish".to_string(),
        core_captions::FlowSettings::default(),
    )
    .expect_err("invalid transcript");
    assert_eq!(error.code, "transcript_invalid");
}

#[test]
fn bundled_presets_are_validated_through_the_codec() {
    let bundled = bundled_presets().expect("bundled presets");
    assert_eq!(bundled.silence["kind"], "silence");
    assert_eq!(bundled.captions["kind"], "captions");
    assert!(bundled.silence["presets"]
        .as_array()
        .is_some_and(|list| !list.is_empty()));
    assert!(bundled.captions["presets"]
        .as_array()
        .is_some_and(|list| !list.is_empty()));
}

#[test]
fn caption_plan_keeps_display_times_and_style_on_the_wire() {
    let value = serde_json::json!({
        "sequenceId": "seq-1",
        "chunks": [{
            "id": "c1",
            "words": [{"text": "hello", "startMs": 1300, "endMs": 1700}],
            "startMs": 1250,
            "endMs": 2400,
            "style": {"font": {"family": "Inter"}}
        }]
    });
    let plan: core_host::CaptionPlan = serde_json::from_value(value).expect("plan");
    assert_eq!(plan.chunks[0].start_ms, Some(1250));
    assert_eq!(plan.chunks[0].end_ms, Some(2400));
    assert_eq!(plan.chunks[0].style["font"]["family"], "Inter");
    let back = serde_json::to_value(&plan).expect("serialize");
    assert_eq!(back["chunks"][0]["startMs"], 1250);
    assert_eq!(back["chunks"][0]["endMs"], 2400);
}

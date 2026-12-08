//! Release-only performance budget from card T1 M6.
//!
//! Run locally with `cargo test --release -- --ignored` in `tests/`.

use core_captions::{flow, BreakRules, Chunk, FlowSettings, FlowStyle, Word};
use std::time::Instant;

#[test]
#[ignore = "release-only performance budget"]
fn reflow_of_seven_thousand_five_hundred_words_in_two_hundred_milliseconds() {
    let mut words = Vec::with_capacity(7_500);
    let mut time = 0_u64;
    for index in 0..7_500 {
        words.push(Word::new(format!("word{index}"), time, time + 200, false));
        time += 230;
    }
    let chunk = Chunk::new("c1", words);
    let settings = FlowSettings {
        style: FlowStyle::FollowSpeech,
        chars_per_line: 40,
        lines: 2,
        line_gap_pct: 12.0,
        min_gap_between_captions_ms: 80,
        max_words_per_caption: 5,
        max_duration_ms: 3_500,
        pause_ms: 200,
        max_cps: Some(40.0),
        min_duration_ms: 300,
    };
    let rules =
        BreakRules::from_json(include_str!("../../../assets/breakrules/en.json")).expect("rules");

    let started = Instant::now();
    let result = flow(&[chunk], "en", &settings, &rules).expect("flow");
    let elapsed = started.elapsed();
    println!(
        "flow of 7,500 words: {:.3} s, {} captions",
        elapsed.as_secs_f64(),
        result.chunks.len()
    );
    assert!(!result.chunks.is_empty());
    assert!(
        elapsed.as_secs_f64() <= 0.200,
        "budget is 200 ms, measured {:.3} ms",
        elapsed.as_secs_f64() * 1000.0
    );
}

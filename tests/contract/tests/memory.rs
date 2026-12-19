//! Memory monitor threshold and warning tests.

use core_host::{
    guard_ok, low_memory_text, projected_growth_mb, warning_needed, warning_text, MemorySample,
    MB_PER_CUT_PLACEHOLDER, PROJECTED_RSS_MAX_FRACTION, TARGET_PC_RAM_MB,
};

fn sample(total: f64, available: f64, rss: Option<f64>) -> MemorySample {
    MemorySample {
        total_mb: total,
        available_mb: available,
        premiere_rss_mb: rss,
    }
}

#[test]
fn thresholds_match_the_author_decisions() {
    assert_eq!(TARGET_PC_RAM_MB, 16_384.0);
    assert!((TARGET_PC_RAM_MB * PROJECTED_RSS_MAX_FRACTION - 9_830.4).abs() < 0.01);
    assert!((MB_PER_CUT_PLACEHOLDER - 2.57).abs() < 1e-9);
}

#[test]
fn free_memory_fractions_and_pause_threshold() {
    let normal = sample(16_384.0, 12_000.0, Some(3_000.0));
    assert!((normal.available_fraction() - 12_000.0 / 16_384.0).abs() < 1e-9);
    assert!(!normal.below_pause_threshold());
    assert!(!normal.guard_breach());
    assert!(guard_ok(&normal));

    // Between 10% and 25%: guard breach but not the product pause threshold.
    let middle = sample(16_384.0, 2_000.0, Some(3_000.0));
    assert!(!middle.below_pause_threshold());
    assert!(middle.guard_breach());
    assert!(!guard_ok(&middle));

    let low = sample(16_384.0, 1_000.0, Some(3_000.0));
    assert!(low.below_pause_threshold());
    assert!(low.guard_breach());

    let high_rss = sample(16_384.0, 12_000.0, Some(10_000.0));
    assert!(!high_rss.below_pause_threshold());
    assert!(high_rss.guard_breach());
    assert_eq!(high_rss.rss_fraction(), Some(10_000.0 / 16_384.0));
}

#[test]
fn projection_uses_mb_per_cut_and_warns_above_60_percent() {
    let normal = sample(16_384.0, 12_000.0, Some(3_000.0));
    // 1,000 cuts * placeholder 2.57 = 2,570 MB; 3,000 + 2,570 = 5,570 < 9,830.
    let growth = projected_growth_mb(1_000, MB_PER_CUT_PLACEHOLDER);
    assert!((growth - 2_570.0).abs() < 1e-6);
    assert!(!warning_needed(&normal, growth));

    // Starting at 8,000 MB + 2,570 = 10,570 > 9,830 -> warning.
    let heavy = sample(16_384.0, 8_000.0, Some(8_000.0));
    assert!(warning_needed(&heavy, growth));
    let text = warning_text(&heavy, growth);
    assert!(text.starts_with("Premiere is using "));
    assert!(text.contains("GB"));
    assert!(text.ends_with("Save and restart Premiere first, or continue."));
    // No Premiere process present: current is 0 and projection alone is below 60%.
    let no_process = sample(16_384.0, 12_000.0, None);
    assert!(!warning_needed(&no_process, growth));
    // Very large run still warns when projection passes 60% alone.
    assert!(warning_needed(&no_process, 10_000.0));
}

#[test]
fn low_memory_prompt_text_names_free_ram() {
    let low = sample(16_384.0, 900.0, Some(2_000.0));
    let text = low_memory_text(&low);
    assert!(text.contains("900 MB"));
    assert!(text.contains("restore"));
}

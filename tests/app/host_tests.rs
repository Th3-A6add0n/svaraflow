//! Tests for the pre-cut memory projection helper.

use super::*;

#[test]
fn memory_warning_uses_sixty_percent_of_host_ram() {
    let sample = core_host::MemorySample {
        total_mb: 16_384.0,
        available_mb: 8_192.0,
        premiere_rss_mb: Some(8_192.0),
    };
    let below = memory_check_for(600, &sample);
    assert!(!below.warning_needed);
    assert_eq!(below.projected_growth_mb, 600.0 * 2.57);
    assert_eq!(below.total_mb, 16_384.0);
    assert_eq!(below.premiere_rss_mb, Some(8_192.0));

    let above = memory_check_for(700, &sample);
    assert!(above.warning_needed);
    assert_eq!(above.projected_growth_mb, 700.0 * 2.57);
}

#[test]
fn memory_warning_without_premiere_rss_projects_from_zero() {
    let sample = core_host::MemorySample {
        total_mb: 16_384.0,
        available_mb: 8_000.0,
        premiere_rss_mb: None,
    };
    assert!(!memory_check_for(100, &sample).warning_needed);
    assert!(memory_check_for(4_000, &sample).warning_needed);
}

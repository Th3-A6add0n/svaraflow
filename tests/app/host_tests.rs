//! Tests for the pre-cut memory projection helper.

use super::*;

#[test]
fn memory_warning_uses_sixty_percent_of_host_ram() {
    let sample = core_host::MemorySample {
        total_mb: 16_384.0,
        available_mb: 8_192.0,
        premiere_rss_mb: Some(8_192.0),
    };
    let below = memory_check_for(3_200, &sample);
    assert!(!below.warning_needed);
    assert_eq!(
        below.projected_growth_mb,
        3_200.0 * core_host::MB_PER_CUT_MEASURED
    );
    assert_eq!(below.total_mb, 16_384.0);
    assert_eq!(below.premiere_rss_mb, Some(8_192.0));

    let above = memory_check_for(3_300, &sample);
    assert!(above.warning_needed);
    assert_eq!(
        above.projected_growth_mb,
        3_300.0 * core_host::MB_PER_CUT_MEASURED
    );
}

#[test]
fn memory_warning_without_premiere_rss_projects_from_zero() {
    let sample = core_host::MemorySample {
        total_mb: 16_384.0,
        available_mb: 8_000.0,
        premiere_rss_mb: None,
    };
    assert!(!memory_check_for(100, &sample).warning_needed);
    assert!(memory_check_for(20_000, &sample).warning_needed);
}

#[test]
fn host_connection_serializes_connected_bridge_components() {
    let connection = HostConnection {
        connected: true,
        host: Some(core_host::DetectedHost {
            id: "premiere".to_string(),
            name: "Adobe Premiere Pro".to_string(),
            version: "26.5.2".to_string(),
            status: core_host::HostStatus::Ready,
            note: String::new(),
        }),
        capabilities: None,
        components: vec![
            core_host::BridgeComponent::Cep,
            core_host::BridgeComponent::Uxp,
        ],
    };
    let value = serde_json::to_value(&connection).expect("host connection json");
    assert_eq!(value["connected"], true);
    assert_eq!(value["components"][0], "cep");
    assert_eq!(value["components"][1], "uxp");
    let decoded: HostConnection = serde_json::from_value(value).expect("round trip");
    assert_eq!(decoded, connection);
}

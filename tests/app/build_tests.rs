//! Tests for development-only host and marker wiring.

use super::*;

#[test]
fn dev_hosts_exist_only_in_development_builds() {
    if cfg!(debug_assertions) {
        assert!(
            dev_installer().is_some(),
            "debug builds provide the mock installer"
        );
    } else {
        assert!(
            dev_installer().is_none(),
            "release builds must not contain the mock installer"
        );
        assert!(
            dev_demo().is_none(),
            "release builds must not contain the demo host"
        );
        assert!(
            !core_host::uxp_dev_compiled(),
            "release builds must not contain the dev-only UXP switch"
        );
        assert!(
            !core_host::uxp_dev_enabled(),
            "release builds must never route to UXP"
        );
    }
}

#[test]
fn uxp_cut_switch_does_not_exist_in_product_builds() {
    assert!(
        !core_host::uxp_dev_compiled(),
        "product builds must not compile the dev-only UXP switch"
    );
    assert!(
        !core_host::uxp_dev_enabled(),
        "the dev-only UXP switch is off by default"
    );
}

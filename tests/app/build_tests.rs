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
    }
}

//! Installer pure-logic tests (real install is exercised in host checks).

use core_host::{
    csxs_version_for_premiere_major, csxs_versions_for_premiere_versions, HostInstaller,
    SystemInstaller,
};

#[test]
fn csxs_version_mapping_matches_supported_premiere_releases() {
    assert_eq!(csxs_version_for_premiere_major(24), Some(12));
    assert_eq!(csxs_version_for_premiere_major(25), Some(12));
    assert_eq!(csxs_version_for_premiere_major(26), Some(12));
    assert_eq!(csxs_version_for_premiere_major(23), Some(11));
    assert_eq!(csxs_version_for_premiere_major(22), Some(11));
    assert_eq!(csxs_version_for_premiere_major(21), None);
    assert_eq!(csxs_version_for_premiere_major(0), None);
}

#[test]
fn csxs_flags_follow_only_installed_premiere_releases() {
    // R13: flag only the CSXS version matching each installed Premiere major.
    assert_eq!(csxs_versions_for_premiere_versions(["26.5.2"]), vec![12]);
    assert_eq!(csxs_versions_for_premiere_versions(["25.0"]), vec![12]);
    assert_eq!(csxs_versions_for_premiere_versions(["23.1"]), vec![11]);
    assert_eq!(
        csxs_versions_for_premiere_versions(["22.0", "26.5.2", "23.6", "24.0"]),
        vec![11, 12]
    );
    assert!(csxs_versions_for_premiere_versions(["21.0", "not-a-version"]).is_empty());
    assert!(csxs_versions_for_premiere_versions(std::iter::empty()).is_empty());
}

#[test]
fn system_installer_reports_its_source_path() {
    let installer = SystemInstaller::new("bridges/premiere-cep");
    assert_eq!(
        installer.extension_source(),
        std::path::Path::new("bridges/premiere-cep")
    );
    assert!(!installer.resolve_scripting_checked());
}

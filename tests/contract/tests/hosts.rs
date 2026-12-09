//! Host table validation and discovery contract tests.

use core_host::{detect_hosts, HostInstaller, HostStatus, HostsConfig, MockInstaller};

const HOSTS_JSON: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/hosts.json"
));

#[test]
fn shipped_host_table_parses_and_classifies_versions() {
    let config = HostsConfig::from_json(HOSTS_JSON).expect("hosts.json");
    assert_eq!(config.hosts.len(), 2);

    assert_eq!(
        config.status_for("premiere", "26.5.2"),
        Some(HostStatus::Ready)
    );
    assert_eq!(
        config.status_for("premiere", "25.6.0"),
        Some(HostStatus::Untested)
    );
    assert_eq!(
        config.status_for("premiere", "24.0.0"),
        Some(HostStatus::Untested)
    );
    assert_eq!(
        config.status_for("premiere", "23.9.9"),
        Some(HostStatus::Unsupported)
    );
    assert_eq!(
        config.status_for("resolve", "21.2.1"),
        Some(HostStatus::Ready)
    );
    assert_eq!(
        config.status_for("resolve", "20.3.2"),
        Some(HostStatus::Untested)
    );
    assert_eq!(
        config.status_for("resolve", "19.1.0"),
        Some(HostStatus::Unsupported)
    );
    assert_eq!(config.status_for("unknown", "1.0"), None);
    assert_eq!(config.status_for("premiere", "not-a-version"), None);
}

#[test]
fn invalid_host_tables_are_rejected() {
    let bad_schema = HOSTS_JSON.replace("\"schemaVersion\": 1", "\"schemaVersion\": 2");
    assert!(HostsConfig::from_json(&bad_schema).is_err());

    let duplicate = HOSTS_JSON.replace("\"id\": \"resolve\"", "\"id\": \"premiere\"");
    assert!(HostsConfig::from_json(&duplicate).is_err());

    let no_tested = HOSTS_JSON.replace("\"testedMajors\": [26]", "\"testedMajors\": []");
    assert!(HostsConfig::from_json(&no_tested).is_err());
}

#[test]
fn detection_never_errors_and_returns_classified_hosts() {
    let config = HostsConfig::from_json(HOSTS_JSON).expect("hosts.json");
    let found = detect_hosts(&config).expect("detect");
    for host in found {
        assert!(matches!(
            host.status,
            HostStatus::Ready | HostStatus::Untested | HostStatus::Unsupported
        ));
        assert!(!host.version.is_empty());
    }
}

#[test]
fn setup_hint_comes_from_the_host_table() {
    let config = HostsConfig::from_json(HOSTS_JSON).expect("hosts.json");
    let info = config.setup_info();
    assert!(info.resolve_scripting.contains("External scripting using"));
    assert!(info.premiere_ready.contains("Restart Premiere"));
}

#[test]
fn mock_installer_tracks_setup_state() {
    let installer = MockInstaller::new();
    assert!(!installer.premiere_installed());
    assert!(!installer.resolve_scripting_checked());
    installer.install_premiere_bridge().expect("install");
    assert!(installer.premiere_installed());
    assert!(installer.check_resolve_scripting().expect("check"));
    assert!(installer.resolve_scripting_checked());
}

#[test]
#[ignore = "local only: asserts the author's installed Premiere 26 and Resolve 20+"]
fn author_pc_has_premiere_26_and_resolve_20_or_later() {
    if !cfg!(windows) {
        return;
    }
    let config = HostsConfig::from_json(HOSTS_JSON).expect("hosts.json");
    let found = detect_hosts(&config).expect("detect");
    let premiere = found
        .iter()
        .find(|host| host.id == "premiere")
        .expect("Premiere Pro not found");
    let resolve = found
        .iter()
        .find(|host| host.id == "resolve")
        .expect("DaVinci Resolve not found");
    assert!(
        core_host::version_major(&premiere.version).is_some_and(|major| major >= 26),
        "Premiere version {} is older than 26",
        premiere.version
    );
    assert!(
        core_host::version_major(&resolve.version).is_some_and(|major| major >= 20),
        "Resolve version {} is older than 20",
        resolve.version
    );
}

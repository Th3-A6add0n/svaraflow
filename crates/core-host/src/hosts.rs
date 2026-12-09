//! Read-only host discovery and the tested-version table.
//!
//! The rules live in `assets/hosts.json` so a host upgrade only edits data.
//! Detection never writes to the host and never launches it.

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::protocol::version_major;

/// Schema version of `hosts.json`.
pub const HOSTS_SCHEMA_VERSION: u32 = 1;

/// One host rule from `hosts.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostRule {
    /// Stable host id, `premiere` or `resolve`.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Major versions that are fully tested.
    pub tested_majors: Vec<u32>,
    /// Exact versions that are fully tested, in addition to the majors.
    #[serde(default)]
    pub tested_versions: Vec<String>,
    /// Oldest major version still allowed with a warning.
    pub min_supported_major: u32,
    /// Optional setup hint, kept here so T4 can correct it without code changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_hint: Option<String>,
    /// Note shown next to the status.
    #[serde(default)]
    pub note: String,
}

/// The `hosts.json` document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HostsConfig {
    /// Document schema version.
    pub schema_version: u32,
    /// One rule per host.
    pub hosts: Vec<HostRule>,
}

/// Readiness of one detected host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HostStatus {
    /// Fully tested version.
    Ready,
    /// Installed but the bridge or scripting setting needs setup.
    NeedsSetup,
    /// Allowed version that is not tested.
    Untested,
    /// Older than the supported floor.
    Unsupported,
}

/// One installed host and its readiness.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedHost {
    /// Host id.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Installed version.
    pub version: String,
    /// Readiness.
    pub status: HostStatus,
    /// Rule note.
    pub note: String,
}

/// Setup instructions that come from the host table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupInfo {
    /// Text shown when the Premiere bridge is installed.
    pub premiere_ready: String,
    /// Path to the Resolve external-scripting preference.
    pub resolve_scripting: String,
}

impl Default for SetupInfo {
    fn default() -> Self {
        Self {
            premiere_ready: "Restart Premiere Pro after the bridge is installed.".to_string(),
            resolve_scripting:
                "Resolve > Preferences > System > General > External scripting using > Local"
                    .to_string(),
        }
    }
}

impl HostsConfig {
    /// Parse and validate the document.
    pub fn from_json(text: &str) -> Result<Self> {
        let config: Self = serde_json::from_str(text)
            .map_err(|error| Error::Hosts(format!("hosts.json is invalid: {error}")))?;
        config.validate()?;
        Ok(config)
    }

    /// Validate ids, versions and the schema version.
    pub fn validate(&self) -> Result<()> {
        if self.schema_version != HOSTS_SCHEMA_VERSION {
            return Err(Error::Hosts(format!(
                "hosts.json schemaVersion must be {HOSTS_SCHEMA_VERSION}"
            )));
        }
        if self.hosts.is_empty() {
            return Err(Error::Hosts("hosts.json has no hosts".to_string()));
        }
        let mut ids = std::collections::HashSet::new();
        for host in &self.hosts {
            if host.id.trim().is_empty() {
                return Err(Error::Hosts("host id is empty".to_string()));
            }
            if !ids.insert(host.id.as_str()) {
                return Err(Error::Hosts(format!("duplicate host id {}", host.id)));
            }
            if host.tested_majors.is_empty() && host.tested_versions.is_empty() {
                return Err(Error::Hosts(format!(
                    "host {} has no tested versions",
                    host.id
                )));
            }
            if host.tested_majors.contains(&0) {
                return Err(Error::Hosts(format!(
                    "host {} lists major 0 as tested",
                    host.id
                )));
            }
        }
        Ok(())
    }

    /// Rule for one host id.
    pub fn rule(&self, id: &str) -> Option<&HostRule> {
        self.hosts.iter().find(|host| host.id == id)
    }

    /// Status of an installed version for a host id.
    pub fn status_for(&self, id: &str, version: &str) -> Option<HostStatus> {
        let rule = self.rule(id)?;
        let major = version_major(version)?;
        if rule.tested_versions.iter().any(|tested| tested == version)
            || rule.tested_majors.contains(&major)
        {
            return Some(HostStatus::Ready);
        }
        if major >= rule.min_supported_major {
            return Some(HostStatus::Untested);
        }
        Some(HostStatus::Unsupported)
    }

    /// Setup instructions from the table, with safe defaults for missing hints.
    pub fn setup_info(&self) -> SetupInfo {
        let mut info = SetupInfo::default();
        if let Some(hint) = self
            .rule("resolve")
            .and_then(|rule| rule.setup_hint.as_deref())
        {
            if !hint.trim().is_empty() {
                info.resolve_scripting = hint.to_string();
            }
        }
        info
    }
}

/// One host installation found by the platform scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledApp {
    /// Host id.
    pub id: String,
    /// Version string.
    pub version: String,
}

/// Detect installed Premiere Pro and DaVinci Resolve installations.
///
/// The scan is read-only. An empty list means the platform scan found no
/// installation or this platform is not supported yet, not that the host is
/// unusable.
pub fn detect_installed() -> Vec<InstalledApp> {
    #[cfg(windows)]
    {
        windows::detect()
    }
    #[cfg(target_os = "macos")]
    {
        macos::detect()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Vec::new()
    }
}

/// Detect and classify every installed host.
pub fn detect_hosts(config: &HostsConfig) -> Result<Vec<DetectedHost>> {
    let mut found = Vec::new();
    for app in detect_installed() {
        let Some(rule) = config.rule(&app.id) else {
            continue;
        };
        let status = config
            .status_for(&app.id, &app.version)
            .unwrap_or(HostStatus::Unsupported);
        found.push(DetectedHost {
            id: app.id,
            name: rule.name.clone(),
            version: app.version,
            status,
            note: rule.note.clone(),
        });
    }
    found.sort_by(|left, right| {
        left.id
            .cmp(&right.id)
            .then_with(|| right.version.cmp(&left.version))
    });
    found.dedup_by(|left, right| left.id == right.id && left.version == right.version);
    Ok(found)
}

#[cfg(windows)]
mod windows {
    use super::InstalledApp;
    use winreg::enums::{
        HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
    };
    use winreg::RegKey;

    const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
    const UNINSTALL_WOW: &str = r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

    fn classify(name: &str) -> Option<&'static str> {
        let lower = name.to_ascii_lowercase();
        if lower.contains("adobe premiere pro") && !lower.contains("elements") {
            Some("premiere")
        } else if lower.contains("davinci resolve") {
            Some("resolve")
        } else {
            None
        }
    }

    fn read_key(root: RegKey, path: &str, apps: &mut Vec<InstalledApp>) {
        let Ok(uninstall) = root.open_subkey_with_flags(path, KEY_READ) else {
            return;
        };
        for item in uninstall.enum_keys().flatten() {
            let Ok(entry) = uninstall.open_subkey_with_flags(&item, KEY_READ) else {
                continue;
            };
            let name: String = entry.get_value("DisplayName").unwrap_or_default();
            let Some(id) = classify(&name) else {
                continue;
            };
            let version: String = entry
                .get_value("DisplayVersion")
                .or_else(|_| entry.get_value("Version"))
                .unwrap_or_default();
            if !version.trim().is_empty() {
                apps.push(InstalledApp {
                    id: id.to_string(),
                    version: version.trim().to_string(),
                });
            }
        }
    }

    pub fn detect() -> Vec<InstalledApp> {
        let mut apps = Vec::new();
        for (root, path) in [
            (RegKey::predef(HKEY_LOCAL_MACHINE), UNINSTALL),
            (RegKey::predef(HKEY_LOCAL_MACHINE), UNINSTALL_WOW),
            (RegKey::predef(HKEY_CURRENT_USER), UNINSTALL),
        ] {
            let _ = (KEY_WOW64_32KEY, KEY_WOW64_64KEY);
            read_key(root, path, &mut apps);
        }
        apps.sort_by(|left, right| left.version.cmp(&right.version));
        apps.dedup_by(|left, right| left.id == right.id && left.version == right.version);
        apps
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::path::Path;

    use super::InstalledApp;

    fn plist_version(app: &Path) -> Option<String> {
        let text = std::fs::read_to_string(app.join("Contents/Info.plist")).ok()?;
        let marker = "<key>CFBundleShortVersionString</key>";
        let rest = text.split_once(marker)?.1;
        let start = rest.find("<string>")? + "<string>".len();
        let end = rest[start..].find("</string>")? + start;
        Some(rest[start..end].trim().to_string())
    }

    pub fn detect() -> Vec<InstalledApp> {
        let mut apps = Vec::new();
        let Ok(entries) = std::fs::read_dir("/Applications") else {
            return apps;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let id = if name.starts_with("Adobe Premiere Pro") {
                "premiere"
            } else if name.starts_with("DaVinci Resolve") {
                "resolve"
            } else {
                continue;
            };
            let path = entry.path();
            if !path.extension().is_some_and(|extension| extension == "app") {
                continue;
            }
            if let Some(version) = plist_version(&path) {
                apps.push(InstalledApp {
                    id: id.to_string(),
                    version,
                });
            }
        }
        apps
    }
}

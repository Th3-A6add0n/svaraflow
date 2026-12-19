//! Host setup interface used by the first-run wizard.
//!
//! [`SystemInstaller`] performs the real per-user Premiere CEP install (copy
//! the CEP extension folder and set `PlayerDebugMode=1` only for the CSXS
//! versions of installed Premiere releases). Its uninstall removes only the
//! extension folder and never changes registry flags. UXP packaging (UPIA
//! `.ccx`) is T7.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::{Error, Result};
use crate::hosts::detect_installed;

/// Extension folder name under the per-user CEP extensions directory.
pub const CEP_EXTENSION_ID: &str = "com.svaraflow.bridge";

/// Setup actions the wizard can ask for.
pub trait HostInstaller: Send + Sync {
    /// Install the Premiere bridge for the current user.
    fn install_premiere_bridge(&self) -> Result<()>;

    /// Remove the Premiere bridge extension for the current user without
    /// touching any registry flag.
    fn uninstall_premiere_bridge(&self) -> Result<()>;

    /// True when the bridge installation is present.
    fn premiere_bridge_installed(&self) -> bool;

    /// True when Resolve external scripting has already been checked.
    fn resolve_scripting_checked(&self) -> bool;

    /// Check that Resolve external scripting is enabled.
    fn check_resolve_scripting(&self) -> Result<bool>;
}

/// A deterministic installer for T3 tests and the mock bridge.
pub struct MockInstaller {
    premiere: AtomicBool,
    resolve: AtomicBool,
}

impl Default for MockInstaller {
    fn default() -> Self {
        Self::new()
    }
}

impl MockInstaller {
    /// A fresh mock: no Premiere bridge, Resolve scripting not checked yet.
    pub fn new() -> Self {
        Self {
            premiere: AtomicBool::new(false),
            resolve: AtomicBool::new(false),
        }
    }

    /// True when the bridge installation has been done in this session.
    pub fn premiere_installed(&self) -> bool {
        self.premiere.load(Ordering::Relaxed)
    }

    /// True when Resolve scripting has been checked successfully.
    pub fn resolve_scripting_checked(&self) -> bool {
        self.resolve.load(Ordering::Relaxed)
    }
}

impl HostInstaller for MockInstaller {
    fn install_premiere_bridge(&self) -> Result<()> {
        self.premiere.store(true, Ordering::Relaxed);
        Ok(())
    }

    fn uninstall_premiere_bridge(&self) -> Result<()> {
        self.premiere.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn premiere_bridge_installed(&self) -> bool {
        self.premiere.load(Ordering::Relaxed)
    }

    fn resolve_scripting_checked(&self) -> bool {
        self.resolve.load(Ordering::Relaxed)
    }

    fn check_resolve_scripting(&self) -> Result<bool> {
        // The mock assumes the user followed the preference hint.
        self.resolve.store(true, Ordering::Relaxed);
        Ok(true)
    }
}

/// Map a Premiere Pro major version to its Adobe CSXS/CEP version.
///
/// Premiere 24 to 26 use CEP 12 (CSXS.12); Premiere 22 to 23 use CSXS.11.
/// Older majors are unsupported and return `None`.
pub fn csxs_version_for_premiere_major(major: u32) -> Option<u32> {
    match major {
        24..=99 => Some(12),
        22 | 23 => Some(11),
        _ => None,
    }
}

/// The CSXS versions that need `PlayerDebugMode=1` for the installed
/// Premiere releases.
pub fn required_csxs_versions() -> Vec<u32> {
    let versions: Vec<String> = detect_installed()
        .into_iter()
        .filter(|app| app.id == "premiere")
        .map(|app| app.version)
        .collect();
    csxs_versions_for_premiere_versions(versions.iter().map(String::as_str))
}

/// Map installed Premiere version strings to the CSXS versions to flag.
///
/// Only majors that map to a supported CSXS version are returned, sorted and
/// deduplicated. This is the pure part of the R13 flag decision, kept separate
/// so tests do not depend on the host PC's installed releases.
pub fn csxs_versions_for_premiere_versions<'a>(
    versions: impl IntoIterator<Item = &'a str>,
) -> Vec<u32> {
    let mut result: Vec<u32> = Vec::new();
    for version in versions {
        let major = version
            .split('.')
            .next()
            .and_then(|part| part.parse::<u32>().ok());
        if let Some(csxs) = major.and_then(csxs_version_for_premiere_major) {
            if !result.contains(&csxs) {
                result.push(csxs);
            }
        }
    }
    result.sort_unstable();
    result
}

/// Real per-user bridge installer.
pub struct SystemInstaller {
    extension_source: PathBuf,
}

impl SystemInstaller {
    /// Create an installer that copies the CEP extension from `extension_source`.
    pub fn new(extension_source: impl Into<PathBuf>) -> Self {
        Self {
            extension_source: extension_source.into(),
        }
    }

    /// Source extension folder.
    pub fn extension_source(&self) -> &Path {
        &self.extension_source
    }

    /// Per-user CEP extensions directory.
    pub fn extensions_dir() -> Result<PathBuf> {
        #[cfg(windows)]
        {
            let roaming = std::env::var_os(concat!("APP", "DATA")).ok_or_else(|| {
                Error::Hosts(
                    "the per-user roaming folder is not set; cannot locate the CEP folder"
                        .to_string(),
                )
            })?;
            Ok(PathBuf::from(roaming)
                .join("Adobe")
                .join("CEP")
                .join("extensions"))
        }
        #[cfg(target_os = "macos")]
        {
            let home = std::env::var_os("HOME").ok_or_else(|| {
                Error::Hosts("HOME is not set; cannot locate the per-user CEP folder".to_string())
            })?;
            Ok(PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("Adobe")
                .join("CEP")
                .join("extensions"))
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let home = std::env::var_os("HOME").ok_or_else(|| {
                Error::Hosts("HOME is not set; cannot locate the per-user CEP folder".to_string())
            })?;
            Ok(PathBuf::from(home)
                .join(".config")
                .join("Adobe")
                .join("CEP")
                .join("extensions"))
        }
    }

    /// Installed target path for `com.svaraflow.bridge`.
    pub fn installed_dir() -> Result<PathBuf> {
        Ok(Self::extensions_dir()?.join(CEP_EXTENSION_ID))
    }

    /// Set `PlayerDebugMode=1` for one CSXS version (Windows registry).
    pub fn set_debug_flag(version: u32) -> Result<()> {
        #[cfg(windows)]
        {
            use winreg::enums::HKEY_CURRENT_USER;
            use winreg::RegKey;
            let key_path = format!("Software\\Adobe\\CSXS.{version}");
            let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
                .create_subkey(&key_path)
                .map_err(|error| Error::Hosts(format!("cannot open {key_path}: {error}")))?;
            key.set_value("PlayerDebugMode", &"1")
                .map_err(|error| Error::Hosts(format!("cannot set PlayerDebugMode: {error}")))?;
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = version;
            Ok(())
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn copy_dir(source: &Path, target: &Path) -> Result<()> {
    std::fs::create_dir_all(target)?;
    for entry in std::fs::read_dir(source)? {
        let entry = entry?;
        let file_name = entry.file_name();
        let destination = target.join(&file_name);
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            copy_dir(&entry.path(), &destination)?;
        } else if file_type.is_file() {
            std::fs::copy(entry.path(), &destination)?;
        }
    }
    Ok(())
}

impl HostInstaller for SystemInstaller {
    fn install_premiere_bridge(&self) -> Result<()> {
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            Err(Error::Hosts(
                "the Premiere bridge installer is not enabled on this platform yet".to_string(),
            ))
        }
        #[cfg(any(windows, target_os = "macos"))]
        {
            if !self.extension_source.is_dir() {
                return Err(Error::Hosts(format!(
                    "CEP extension source folder is missing: {}",
                    self.extension_source.display()
                )));
            }
            let extensions = Self::extensions_dir()?;
            std::fs::create_dir_all(&extensions)?;
            let target = extensions.join(CEP_EXTENSION_ID);
            if target.exists() {
                std::fs::remove_dir_all(&target)?;
            }
            copy_dir(&self.extension_source, &target)?;
            for version in required_csxs_versions() {
                Self::set_debug_flag(version)?;
            }
            Ok(())
        }
    }

    fn uninstall_premiere_bridge(&self) -> Result<()> {
        let target = Self::installed_dir()?;
        if target.exists() {
            std::fs::remove_dir_all(&target)?;
        }
        // Registry flags are deliberately left unchanged (author rule).
        Ok(())
    }

    fn premiere_bridge_installed(&self) -> bool {
        Self::installed_dir()
            .map(|dir| dir.is_dir())
            .unwrap_or(false)
    }

    fn resolve_scripting_checked(&self) -> bool {
        false
    }

    fn check_resolve_scripting(&self) -> Result<bool> {
        Ok(false)
    }
}

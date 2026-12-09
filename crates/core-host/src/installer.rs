//! Host setup interface used by the first-run wizard.
//!
//! T7 replaces the mock with the real per-user CEP install and the Resolve
//! scripting probe. The interface stays here so the UI has one contract.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::error::Result;

/// Setup actions the wizard can ask for.
pub trait HostInstaller: Send + Sync {
    /// Install the Premiere bridge for the current user.
    fn install_premiere_bridge(&self) -> Result<()>;

    /// True when the bridge installation is present.
    fn premiere_bridge_installed(&self) -> bool;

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

    fn premiere_bridge_installed(&self) -> bool {
        self.premiere.load(Ordering::Relaxed)
    }

    fn check_resolve_scripting(&self) -> Result<bool> {
        // The mock assumes the user followed the preference hint.
        self.resolve.store(true, Ordering::Relaxed);
        Ok(true)
    }
}

//! Development-only switches.
//!
//! The UXP cut is parked. Its routing exists only in builds compiled with the
//! `uxp-dev` cargo feature (dev tools, tests) and, inside those builds, only
//! while `SVARFLOW_UXP_DEV=1` is set. Product release builds never enable the
//! feature, so the switch does not exist there and every host operation uses
//! the stable CEP executor.

/// True when this build contains the dev-only UXP switch and it is enabled.
pub fn uxp_dev_enabled() -> bool {
    #[cfg(feature = "uxp-dev")]
    {
        std::env::var("SVARFLOW_UXP_DEV")
            .map(|value| value == "1")
            .unwrap_or(false)
    }
    #[cfg(not(feature = "uxp-dev"))]
    {
        false
    }
}

/// True when the dev-only UXP switch was compiled into this build.
pub const fn uxp_dev_compiled() -> bool {
    cfg!(feature = "uxp-dev")
}

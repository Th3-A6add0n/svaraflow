//! Host memory monitoring for run orchestration (card T5a M1.4).
//!
//! The app samples Premiere's RSS and the machine's available RAM. The
//! projection uses the MB-per-cut factor measured in T5a M5 UXP-cut run
//! (0.50 MB per cut/range, rounded up from 0.4922 peak per range).
//! Between batches, available RAM below 10% pauses the run and asks the user.
//! The guarded-session thresholds (free RAM >= 25% of total and Premiere RSS
//! <= 60% of total) are exposed for series guards and tests.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// Guarded-session minimum available RAM fraction (AGENTS.md rule 18).
pub const FREE_MIN_FRACTION: f64 = 0.25;
/// Guarded-session maximum Premiere RSS fraction of host RAM (AGENTS.md rule 18).
pub const RSS_MAX_FRACTION: f64 = 0.60;
/// Product pause threshold between batches (card M1.4).
pub const FREE_PAUSE_FRACTION: f64 = 0.10;
/// Target PC RAM used for the pre-cut warning projection (16 GB PC, 60% = 9,830 MB).
pub const TARGET_PC_RAM_MB: f64 = 16_384.0;
/// Warning threshold fraction of the PC RAM (author decision, card M3).
pub const PROJECTED_RSS_MAX_FRACTION: f64 = 0.60;
/// Measured MB of Premiere RSS growth per cut (removal range): 0.50 MB,
/// from the T5a M5 memory-RP1000 run on the final UXP single-fetch cut tree
/// (peak +487.3 MB / 990 ranges = 0.4922, rounded up to 0.50; H-332/H-336).
/// The earlier 1.40 MB/cut value came from the superseded sequence-razor cut.
pub const MB_PER_CUT_MEASURED: f64 = 0.50;

/// One memory sample.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemorySample {
    /// Total machine RAM in MB.
    pub total_mb: f64,
    /// Available physical RAM in MB.
    pub available_mb: f64,
    /// Premiere RSS in MB, when Premiere is running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub premiere_rss_mb: Option<f64>,
}

impl MemorySample {
    /// Available RAM as a fraction of total RAM.
    pub fn available_fraction(&self) -> f64 {
        if self.total_mb <= 0.0 {
            0.0
        } else {
            self.available_mb / self.total_mb
        }
    }

    /// Premiere RSS as a fraction of total RAM.
    pub fn rss_fraction(&self) -> Option<f64> {
        if self.total_mb <= 0.0 {
            return None;
        }
        self.premiere_rss_mb.map(|rss| rss / self.total_mb)
    }

    /// Below the 10% free-RAM pause threshold.
    pub fn below_pause_threshold(&self) -> bool {
        self.total_mb > 0.0 && self.available_fraction() < FREE_PAUSE_FRACTION
    }

    /// Exceeds the guarded-session memory rule (AGENTS.md 18).
    pub fn guard_breach(&self) -> bool {
        if self.total_mb <= 0.0 {
            return true;
        }
        if self.available_fraction() < FREE_MIN_FRACTION {
            return true;
        }
        self.rss_fraction()
            .is_some_and(|fraction| fraction > RSS_MAX_FRACTION)
    }
}

/// Sampling source for run orchestration; always available in tests.
pub trait MemorySampler: Send + Sync {
    /// Take one sample of machine RAM and Premiere RSS.
    fn sample(&self) -> MemorySample;
}

/// Production sampler backed by `sysinfo`.
pub struct SysInfoSampler {
    system: Mutex<sysinfo::System>,
}

impl Default for SysInfoSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl SysInfoSampler {
    /// Create a sampler with a fresh `System`.
    pub fn new() -> Self {
        Self {
            system: Mutex::new(sysinfo::System::new()),
        }
    }
}

impl MemorySampler for SysInfoSampler {
    fn sample(&self) -> MemorySample {
        let mut system = match self.system.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        system.refresh_memory();
        let total_mb = system.total_memory() as f64 / 1_000_000.0;
        let available_mb = system.available_memory() as f64 / 1_000_000.0;
        system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        let mut rss = 0_f64;
        let mut found = false;
        for process in system.processes().values() {
            let name = process.name().to_string_lossy().to_ascii_lowercase();
            if name == "adobe premiere pro.exe" || name == "adobe premiere pro" {
                rss += process.memory() as f64 / 1_000_000.0;
                found = true;
            }
        }
        MemorySample {
            total_mb,
            available_mb,
            premiere_rss_mb: found.then_some(rss),
        }
    }
}

/// Projected RSS after a run: current RSS plus measured MB per cut times cuts.
pub fn projected_growth_mb(cuts: usize, mb_per_cut: f64) -> f64 {
    cuts as f64 * mb_per_cut
}

/// True when the projected total Premiere RSS passes 60% of the PC's RAM.
pub fn warning_needed(sample: &MemorySample, projected_growth_mb: f64) -> bool {
    if sample.total_mb <= 0.0 {
        return false;
    }
    let current = sample.premiere_rss_mb.unwrap_or(0.0);
    (current + projected_growth_mb) > sample.total_mb * PROJECTED_RSS_MAX_FRACTION
}

/// Pre-cut warning text (card M3; the UI owns the localised string table).
pub fn warning_text(sample: &MemorySample, projected_growth_mb: f64) -> String {
    let current_gb = sample.premiere_rss_mb.unwrap_or(0.0) / 1024.0;
    let growth_gb = projected_growth_mb / 1024.0;
    format!(
        "Premiere is using {current_gb:.1} GB. This run may need about {growth_gb:.1} GB more. Save and restart Premiere first, or continue."
    )
}

/// User decision after a low-memory pause between batches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MemoryChoice {
    /// Continue the remaining batches.
    Continue,
    /// Stop at the batch boundary and restore the backup.
    StopAndRestore,
}

/// Low-memory prompt shown between batches.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryPrompt {
    /// Latest memory sample.
    pub sample: MemorySample,
    /// Batch index that would run next.
    pub next_batch_index: u32,
    /// Human-readable sentence for the UI.
    pub message: String,
}

/// Build the low-memory prompt text for a sample.
pub fn low_memory_text(sample: &MemorySample) -> String {
    format!(
        "Only {:.0} MB of RAM is free. Continue, or stop and restore the backup?",
        sample.available_mb
    )
}

/// Check the guarded-session rule against a sample (used by series tooling).
pub fn guard_ok(sample: &MemorySample) -> bool {
    !sample.guard_breach()
}

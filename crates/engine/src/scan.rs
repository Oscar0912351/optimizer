//! The whole scan (01 §3.3 step 1): the system profile and the state of
//! every tweak in the catalogue. Writes nothing.

use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::catalog::Catalog;
use crate::ops::SystemReader;
use crate::profile::{self, ScanError, ScanProgress, ScanStep, SystemProfile};
use crate::state::{tweak_states, TweakStatus};
use crate::sys::wmi::ComScope;

/// A scan with tweak state (01 §6). Plans are built from it, and `apply`
/// recomputes them from the same scan (04 §12).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ScanResult {
    /// Identifies the scan a plan belongs to.
    pub scan_id: String,
    pub catalog_version: u32,
    /// The whole scan, tweak state included (02 §8: at most 5 seconds).
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub duration_ms: u64,
    pub profile: SystemProfile,
    pub states: Vec<TweakStatus>,
}

pub fn scan(
    catalog: &Catalog,
    mut on_progress: impl FnMut(ScanProgress),
) -> Result<ScanResult, ScanError> {
    let started = Instant::now();
    let _com = ComScope::enter();
    let profile = profile::scan(&catalog.package_families(), &mut on_progress)?;
    let total = ScanStep::ALL.len() as u32;
    on_progress(ScanProgress {
        step: ScanStep::TweakState,
        completed: total - 1,
        total,
    });
    let tweak_started = Instant::now();
    let states = tweak_states(&profile, catalog, &mut SystemReader::new(&profile));
    log::info!(
        "scan: tweak state in {} ms",
        tweak_started.elapsed().as_millis()
    );
    let scan_id = format!("{:x}", profile.scanned_at.unix_timestamp_nanos());
    Ok(ScanResult {
        scan_id,
        catalog_version: catalog.version,
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        profile,
        states,
    })
}

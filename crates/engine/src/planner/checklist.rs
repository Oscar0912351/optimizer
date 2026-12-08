//! Findings for the manual checklist (02 §5): things the scan can see but
//! the app does not change in v1. A finding is shown only when it is sure.
//! RAM below its rated speed (02 §11), an old GPU driver and little free
//! space have no safe rule or threshold yet and are not reported (see
//! DECISIONS, fase 3).

use serde::{Deserialize, Serialize};

use crate::profile::{Chassis, GpuKind, Media, Probe, SystemProfile};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "finding", rename_all = "snake_case")]
pub enum Finding {
    /// The display runs below its highest refresh rate at this resolution.
    RefreshBelowMax {
        /// Index into `displays`.
        #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
        display: usize,
        name: Option<String>,
        current_hz: u32,
        max_hz: u32,
    },
    /// The display is connected to the integrated GPU although the machine
    /// has a discrete one.
    DisplayOnIntegratedGpu {
        #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
        display: usize,
        name: Option<String>,
    },
    SystemDiskIsHdd,
    /// Only one memory module. Only on desktops; on laptops with soldered
    /// memory the count is not sure (02 §5).
    SingleMemoryModule,
}

pub fn findings(profile: &SystemProfile) -> Vec<Finding> {
    let mut found = Vec::new();
    let gpus = profile.gpus.known().map(Vec::as_slice).unwrap_or_default();
    let has_discrete = gpus
        .iter()
        .any(|g| g.kind == Probe::Known(GpuKind::Discrete));
    for (index, display) in profile
        .displays
        .known()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .enumerate()
    {
        let name = display.name.known().cloned();
        if let (Probe::Known(mode), Probe::Known(max)) = (&display.mode, &display.max_refresh_hz) {
            if mode.refresh_hz < *max {
                found.push(Finding::RefreshBelowMax {
                    display: index,
                    name: name.clone(),
                    current_hz: mode.refresh_hz,
                    max_hz: *max,
                });
            }
        }
        let on_integrated = display
            .gpu
            .and_then(|i| gpus.get(i))
            .is_some_and(|g| g.kind == Probe::Known(GpuKind::Integrated));
        if on_integrated && has_discrete {
            found.push(Finding::DisplayOnIntegratedGpu {
                display: index,
                name,
            });
        }
    }
    let disks = profile
        .storage
        .disks
        .known()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if disks
        .iter()
        .any(|d| d.is_system == Probe::Known(true) && d.media == Probe::Known(Media::Hdd))
    {
        found.push(Finding::SystemDiskIsHdd);
    }
    if profile.chassis == Probe::Known(Chassis::Desktop)
        && profile.memory.modules.known().is_some_and(|m| m.len() == 1)
    {
        found.push(Finding::SingleMemoryModule);
    }
    found
}

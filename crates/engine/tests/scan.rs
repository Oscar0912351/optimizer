//! Scans this machine. Reads only; nothing is written (09 §1).

use ossi_engine::profile::{scan, Probe, ScanStep, UnknownReason};

#[test]
fn scan_reports_every_step_and_keeps_its_budget() {
    let mut steps = Vec::new();
    let profile = scan(|progress| steps.push(progress.step)).unwrap();
    assert_eq!(steps, ScanStep::ALL);
    // 02 §8: at most 5 seconds.
    assert!(
        profile.duration_ms < 5_000,
        "scan took {} ms",
        profile.duration_ms
    );
    assert!(profile.cpu.physical_cores.is_known());
    assert!(profile.memory.total_bytes.is_known());
}

#[test]
fn scan_contains_no_names_of_this_machine_or_user() {
    let profile = scan(|_| {}).unwrap();
    let json = serde_json::to_string(&profile).unwrap().to_lowercase();
    for variable in ["COMPUTERNAME", "USERNAME"] {
        let Ok(value) = std::env::var(variable) else {
            continue;
        };
        assert!(
            !json.contains(&value.to_lowercase()),
            "the profile contains {variable}"
        );
    }
}

#[test]
fn sources_that_need_elevation_say_so() {
    let profile = scan(|_| {}).unwrap();
    if profile.environment.elevated {
        return;
    }
    assert!(matches!(
        profile.security.system_drive_encryption,
        Probe::Unknown(UnknownReason::NeedsElevation)
    ));
    assert!(matches!(
        profile.security.secure_boot,
        Probe::Unknown(UnknownReason::NeedsElevation)
    ));
}

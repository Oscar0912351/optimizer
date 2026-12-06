//! The planner tests from 04 §14 on the fixed profiles (09 fase 1). The
//! tweak state comes from a fake reader, so no test touches Windows.

#![allow(clippy::unwrap_used, reason = "tests")]

use super::*;
use crate::catalog::ops::{OpRead, StartupEntry, StartupLocation};
use crate::catalog::{Catalog, Operation};
use crate::ops::OpReader;
use crate::profile::{Probe, ProbeResult, SystemProfile};
use crate::state::tweak_states;

fn profile(name: &str) -> SystemProfile {
    let text = match name {
        "amd_desktop" => include_str!("../../tests/profiles/amd_desktop.json"),
        "amd_x3d_dual_ccd" => include_str!("../../tests/profiles/amd_x3d_dual_ccd.json"),
        "intel_hybrid" => include_str!("../../tests/profiles/intel_hybrid.json"),
        "laptop" => include_str!("../../tests/profiles/laptop.json"),
        "virtual_machine" => include_str!("../../tests/profiles/virtual_machine.json"),
        other => panic!("no profile {other}"),
    };
    serde_json::from_str(text).unwrap()
}

/// Every place either already as wanted, or not.
struct Fake {
    applied: bool,
}

fn target(op: &Operation) -> Target {
    match op {
        Operation::StartupEntry { .. } => unreachable!("expanded in read"),
        Operation::DeviceSetting { class, keyword, .. } => Target::Device {
            class: *class,
            instance: "0001".into(),
            adapter: Probe::Known("Test adapter".into()),
            keyword: keyword.clone(),
        },
        other => Target::OptionalFeature {
            name: other.kind().into(),
        },
    }
}

fn other_than(value: &OpValue) -> OpValue {
    match value {
        OpValue::Bool(b) => OpValue::Bool(!b),
        OpValue::Absent => OpValue::Package("Test.App_1.0.0.0_x64__test".into()),
        _ => OpValue::Absent,
    }
}

impl OpReader for Fake {
    fn read(&mut self, op: &Operation) -> ProbeResult<Vec<OpRead>> {
        let current = if self.applied {
            op.desired()
        } else {
            other_than(&op.desired())
        };
        if let Operation::StartupEntry { .. } = op {
            return Ok(["Steam", "Spotify"]
                .into_iter()
                .map(|name| OpRead {
                    target: Target::StartupEntry(StartupEntry {
                        id: format!("run-user:{name}"),
                        name: name.into(),
                        location: StartupLocation::RunUser,
                        publisher: None,
                    }),
                    current: current.clone(),
                    default: None,
                })
                .collect());
        }
        Ok(vec![OpRead {
            target: target(op),
            current,
            default: None,
        }])
    }
}

fn scan_of(profile: SystemProfile, catalog: &Catalog, applied: bool) -> ScanResult {
    let states = tweak_states(&profile, catalog, &mut Fake { applied });
    ScanResult {
        scan_id: "test".into(),
        catalog_version: catalog.version,
        duration_ms: 0,
        profile,
        states,
    }
}

fn plans_for(name: &str) -> Plans {
    let catalog = Catalog::embedded().unwrap();
    build_plans(
        &scan_of(profile(name), &catalog, false),
        &catalog,
        &Preferences::default(),
    )
}

fn item<'a>(plan: &'a Plan, id: &str) -> Option<&'a PlanItem> {
    plan.items.iter().find(|i| i.tweak == id)
}

fn reason<'a>(plan: &'a Plan, id: &str) -> Option<&'a SkipReason> {
    plan.skipped
        .iter()
        .find(|s| s.tweak == id)
        .map(|s| &s.reason)
}

const HARDWARE: [&str; 5] = [
    "power.mode.best-performance",
    "power.plan.performance",
    "gaming.hags.on",
    "network.eee.off",
    "network.interrupt-moderation.off",
];

#[test]
fn intel_hybrid_with_rtx_40_gets_hags_and_the_own_power_plan() {
    let plans = plans_for("intel_hybrid");
    assert!(item(&plans.optimized, "gaming.hags.on").is_some());
    assert!(item(&plans.optimized, "power.mode.best-performance").is_some());
    assert!(item(&plans.all_in, "power.plan.performance").is_some());
    assert_eq!(
        reason(&plans.all_in, "power.mode.best-performance"),
        Some(&SkipReason::Replaced("power.plan.performance".into()))
    );
}

#[test]
fn x3d_with_two_chiplets_keeps_balanced_and_the_power_mode() {
    let plans = plans_for("amd_x3d_dual_ccd");
    assert_eq!(
        reason(&plans.all_in, "power.plan.performance"),
        Some(&SkipReason::NotApplicable)
    );
    assert!(item(&plans.all_in, "power.mode.best-performance").is_some());
    // A Radeon supports HAGS but has no DLSS Frame Generation (03 §4.2).
    assert_eq!(
        reason(&plans.optimized, "gaming.hags.on"),
        Some(&SkipReason::NotApplicable)
    );
}

#[test]
fn a_laptop_with_modern_standby_on_battery_keeps_the_power_mode_on_mains_only() {
    let plans = plans_for("laptop");
    assert_eq!(
        reason(&plans.all_in, "power.plan.performance"),
        Some(&SkipReason::NotApplicable)
    );
    assert!(item(&plans.optimized, "power.mode.best-performance").is_some());
    assert!(item(&plans.all_in, "power.mode.best-performance").is_some());
    let catalog = Catalog::embedded().unwrap();
    for op in catalog.tweaks.iter().flat_map(|t| &t.ops) {
        if let Operation::PowerMode { source, .. } = op {
            assert_eq!(*source, crate::catalog::ops::PowerSourceKind::Ac);
        }
    }
    // Home: the Defender policy is only documented for Pro and up (03 §4.6).
    assert_eq!(
        reason(&plans.all_in, "security.defender-realtime.off"),
        Some(&SkipReason::NotApplicable)
    );
}

#[test]
fn a_virtual_machine_gets_no_hardware_tweaks() {
    let plans = plans_for("virtual_machine");
    for id in HARDWARE {
        assert_eq!(
            reason(&plans.all_in, id),
            Some(&SkipReason::NotApplicable),
            "{id}"
        );
    }
}

#[test]
fn a_machine_where_everything_is_set_gets_empty_plans() {
    let catalog = Catalog::embedded().unwrap();
    for name in ["amd_desktop", "intel_hybrid", "laptop"] {
        let plans = build_plans(
            &scan_of(profile(name), &catalog, true),
            &catalog,
            &Preferences::default(),
        );
        assert!(plans.optimized.items.is_empty(), "{name}");
        assert!(plans.all_in.items.is_empty(), "{name}");
        assert_eq!(plans.optimized.summary, PlanSummary::default());
        for skipped in plans.all_in.skipped {
            assert!(
                matches!(
                    skipped.reason,
                    SkipReason::AlreadySet | SkipReason::NotApplicable
                ),
                "{name}: {skipped:?}"
            );
        }
    }
}

#[test]
fn unknown_fields_keep_their_tweaks_out_with_the_reason() {
    let catalog = Catalog::embedded().unwrap();
    let mut desktop = profile("amd_desktop");
    desktop.power.modern_standby = Probe::Unknown(UnknownReason::NeedsElevation);
    desktop.apps.packages = Probe::Unknown(UnknownReason::OtherUser);
    let plans = build_plans(
        &scan_of(desktop, &catalog, false),
        &catalog,
        &Preferences::default(),
    );
    assert_eq!(
        reason(&plans.all_in, "power.plan.performance"),
        Some(&SkipReason::Unknown(UnknownReason::NeedsElevation))
    );
    assert_eq!(
        reason(&plans.all_in, "apps.remove.teams"),
        Some(&SkipReason::Unknown(UnknownReason::OtherUser))
    );
    assert!(plans
        .all_in
        .items
        .iter()
        .all(|i| !i.tweak.starts_with("apps.")));
}

#[test]
fn a_read_that_fails_keeps_the_tweak_out() {
    struct Failing;
    impl OpReader for Failing {
        fn read(&mut self, _: &Operation) -> ProbeResult<Vec<OpRead>> {
            Err(UnknownReason::NeedsElevation)
        }
    }
    let catalog = Catalog::embedded().unwrap();
    let profile = profile("amd_desktop");
    let states = tweak_states(&profile, &catalog, &mut Failing);
    let scan = ScanResult {
        scan_id: "test".into(),
        catalog_version: catalog.version,
        duration_ms: 0,
        profile,
        states,
    };
    let plans = build_plans(&scan, &catalog, &Preferences::default());
    assert!(plans.optimized.items.is_empty());
    assert!(plans.all_in.items.is_empty());
}

#[test]
fn tamper_protection_blocks_the_defender_tweak() {
    let plans = plans_for("amd_desktop");
    assert_eq!(
        reason(&plans.all_in, "security.defender-realtime.off"),
        Some(&SkipReason::Blocked(BlockReason::TamperProtection))
    );
}

#[test]
fn the_same_input_gives_the_same_plans_byte_for_byte() {
    for name in ["amd_desktop", "laptop", "virtual_machine"] {
        let a = serde_json::to_string(&plans_for(name)).unwrap();
        let b = serde_json::to_string(&plans_for(name)).unwrap();
        assert_eq!(a, b, "{name}");
    }
}

#[test]
fn all_in_contains_optimized_except_what_it_replaces() {
    for name in [
        "amd_desktop",
        "amd_x3d_dual_ccd",
        "intel_hybrid",
        "laptop",
        "virtual_machine",
    ] {
        let plans = plans_for(name);
        for optimized in &plans.optimized.items {
            let kept = item(&plans.all_in, &optimized.tweak).is_some();
            let replaced = matches!(
                reason(&plans.all_in, &optimized.tweak),
                Some(SkipReason::Replaced(_))
            );
            assert!(kept || replaced, "{name}: {}", optimized.tweak);
        }
    }
}

#[test]
fn optimized_never_costs_more_than_power() {
    let plans = plans_for("intel_hybrid");
    assert!(plans
        .optimized
        .items
        .iter()
        .all(|i| i.costs.iter().all(|c| *c == Cost::Power)));
}

#[test]
fn the_summary_counts_costs_reboot_and_irreversible_by_name() {
    let plans = plans_for("virtual_machine");
    let summary = &plans.all_in.summary;
    assert_eq!(summary.count as usize, plans.all_in.items.len());
    assert_eq!(summary.reboot, Reboot::Required);
    assert_eq!(summary.irreversible.len(), 13);
    assert!(summary
        .irreversible
        .contains(&"security.bitlocker.off".to_owned()));
    assert_eq!(summary.per_cost.get(&Cost::Irreversible), Some(&13));
}

#[test]
fn deselected_tweaks_and_startup_apps_are_remembered() {
    let catalog = Catalog::embedded().unwrap();
    let scan = scan_of(profile("amd_desktop"), &catalog, false);
    let prefs = Preferences {
        excluded: [
            "comfort.uac.no-prompt".to_owned(),
            "background.startup-apps/run-user:Steam".to_owned(),
        ]
        .into(),
    };
    let plans = build_plans(&scan, &catalog, &prefs);
    let uac = item(&plans.all_in, "comfort.uac.no-prompt").unwrap();
    assert!(!uac.selected);
    let startup = item(&plans.all_in, "background.startup-apps").unwrap();
    assert!(startup.selected);
    let steam = startup
        .changes
        .iter()
        .find(|c| c.id.as_deref() == Some("background.startup-apps/run-user:Steam"))
        .unwrap();
    assert!(!steam.selected);
    let all = build_plans(&scan, &catalog, &Preferences::default());
    assert_eq!(plans.all_in.summary.count + 1, all.all_in.summary.count);
    assert_eq!(plans.all_in.summary.changes + 2, all.all_in.summary.changes);
}

#[test]
fn select_rejects_ids_that_are_not_in_the_plan() {
    let catalog = Catalog::embedded().unwrap();
    let plans = plans_for("amd_desktop");
    assert_eq!(
        select(
            &plans,
            &catalog,
            PlanKind::Optimized,
            &["comfort.uac.no-prompt".into()]
        ),
        Err(PlanError::NotInPlan {
            id: "comfort.uac.no-prompt".into()
        })
    );
    assert!(select(&plans, &catalog, PlanKind::AllIn, &["made.up".into()]).is_err());
    let plan = select(
        &plans,
        &catalog,
        PlanKind::AllIn,
        &[
            "comfort.uac.no-prompt".into(),
            "background.startup-apps/run-user:Spotify".into(),
        ],
    )
    .unwrap();
    assert!(item(&plan, "comfort.uac.no-prompt").is_none());
    let startup = item(&plan, "background.startup-apps").unwrap();
    assert_eq!(startup.changes.len(), 1);
}

#[test]
fn deselecting_a_required_tweak_deselects_those_that_need_it() {
    let toml = r#"
[[tweak]]
id = "background.base"
tier = "allin"
group = "performance"
costs = []
evidence = "A"
effect = "documented"
reboot = "none"
lifecycle = "active"
sources = ["https://learn.microsoft.com/example"]
[[tweak.op]]
type = "registry_value"
hive = "machine"
key = 'SOFTWARE\OSSI Test'
name = "Base"
value = { dword = 1 }

[[tweak]]
id = "background.extra"
tier = "allin"
group = "performance"
costs = []
evidence = "A"
effect = "documented"
requires = ["background.base"]
reboot = "none"
lifecycle = "active"
sources = ["https://learn.microsoft.com/example"]
[[tweak.op]]
type = "registry_value"
hive = "machine"
key = 'SOFTWARE\OSSI Test'
name = "Extra"
value = { dword = 1 }
"#;
    let catalog = Catalog::parse(&[("background", toml)]).unwrap();
    let scan = scan_of(profile("amd_desktop"), &catalog, false);
    let plans = build_plans(&scan, &catalog, &Preferences::default());
    assert_eq!(plans.all_in.summary.count, 2);
    let plan = select(
        &plans,
        &catalog,
        PlanKind::AllIn,
        &["background.base".into()],
    )
    .unwrap();
    assert!(plan.items.is_empty());

    // A required tweak that is neither in the plan nor set keeps the other out.
    let mut scan = scan;
    scan.states[0].state = TweakState::Unknown(UnknownReason::NeedsElevation);
    let plans = build_plans(&scan, &catalog, &Preferences::default());
    assert_eq!(
        reason(&plans.all_in, "background.extra"),
        Some(&SkipReason::RequiresMissing("background.base".into()))
    );
}

#[test]
fn the_checklist_shows_only_sure_findings() {
    assert_eq!(
        plans_for("amd_desktop").checklist,
        vec![Finding::RefreshBelowMax {
            display: 1,
            name: profile("amd_desktop").displays.known().unwrap()[1]
                .name
                .known()
                .cloned(),
            current_hz: 120,
            max_hz: 144,
        }]
    );
    assert!(plans_for("virtual_machine")
        .checklist
        .contains(&Finding::SingleMemoryModule));
    assert!(!plans_for("laptop")
        .checklist
        .contains(&Finding::SingleMemoryModule));
}

#[test]
fn every_condition_field_exists_in_every_fixed_profile() {
    use crate::catalog::condition::resolve;
    use crate::catalog::fields::{Kind, ROOT};
    use serde_json::Value;

    fn check(value: &Value, path: &str, kind: Kind, profile: &str) {
        match resolve(value, path) {
            Ok(found) => {
                let fits = match kind {
                    Kind::Bool => found.is_boolean(),
                    Kind::Number => found.is_u64(),
                    Kind::Text(allowed) => found
                        .as_str()
                        .is_some_and(|s| allowed.is_empty() || allowed.contains(&s)),
                    Kind::TextList => found
                        .as_array()
                        .is_some_and(|a| a.iter().all(Value::is_string)),
                    Kind::List(fields) => match found.as_array() {
                        Some(items) => {
                            for element in items {
                                for (name, kind) in fields {
                                    check(element, name, *kind, profile);
                                }
                            }
                            true
                        }
                        None => false,
                    },
                };
                assert!(fits, "{profile}: {path} = {found}");
            }
            Err(UnknownReason::Failed(message)) => panic!("{profile}: {path}: {message}"),
            Err(_) => {}
        }
    }

    for name in [
        "amd_desktop",
        "amd_x3d_dual_ccd",
        "intel_hybrid",
        "laptop",
        "virtual_machine",
    ] {
        let context = Context::new(&profile(name));
        for (path, kind) in ROOT {
            check(&context.0, path, *kind, name);
        }
    }
}

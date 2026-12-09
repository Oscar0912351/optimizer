//! Writes against a test key (05 §14, first row): read, write, verify and
//! restore, including `Absent` → written → `Absent` with the keys the write
//! created. These write to Windows, so they only run in the test VM (09
//! fase 4, B41): elevated, with `OSSI_VM=1`, and with `--ignored`:
//!
//! ```text
//! set OSSI_VM=1
//! cargo test -p ossi-engine --test vm_write -- --ignored --test-threads=1
//! ```

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

use ossi_engine::apply::OpSystem;
use ossi_engine::catalog::{Catalog, OpValue, Operation};
use ossi_engine::ops::{OpReader, SystemOps};
use ossi_engine::run::OpSnapshot;
use ossi_engine::ComScope;

const KEY: &str = r"SOFTWARE\OSSI Optimizer Test\Inner";

fn in_vm() -> bool {
    std::env::var("OSSI_VM").as_deref() == Ok("1")
}

fn ops() -> Vec<Operation> {
    let text = format!(
        r#"
[[tweak]]
id = "test.vm"
tier = "optimized"
group = "performance"
costs = []
evidence = "A"
effect = "documented"
reboot = "none"
lifecycle = "candidate"
sources = ["https://learn.microsoft.com/"]

[[tweak.op]]
type = "registry_value"
hive = "machine"
key = '{KEY}'
name = "Value"
value = {{ dword = 1 }}

[[tweak.op]]
type = "registry_string_field"
hive = "user"
key = '{KEY}'
name = "Fields"
field = "Wanted"
value = "1"
"#
    );
    let catalog = Catalog::parse(&[("gaming", &text)]).unwrap();
    catalog.get("test.vm").unwrap().ops.clone()
}

/// Write, verify by reading back, restore, verify the original is back.
fn round_trip(sys: &mut SystemOps<'_>, op: &Operation) {
    let read = sys.read(op).unwrap().remove(0);
    let (before, created) = sys.snapshot(op, &read.target).unwrap();
    assert_eq!(before, OpValue::Absent, "start from a clean VM checkpoint");
    assert!(!created.is_empty(), "the test key should not exist yet");
    sys.write(op, &read.target).unwrap();
    let after = sys.read(op).unwrap().remove(0);
    assert!(op.matches(&after), "read back {after:?}");
    let snapshot = OpSnapshot {
        op: 0,
        kind: op.kind().into(),
        target: read.target.clone(),
        before: before.clone(),
        written: op.desired(),
        created,
    };
    assert_eq!(sys.restore(op, &snapshot).unwrap(), None);
    let (now, created_again) = sys.snapshot(op, &read.target).unwrap();
    assert!(op.restored(&before, &now), "restored to {now:?}");
    assert!(!created_again.is_empty(), "the created keys are gone again");
}

#[test]
#[ignore = "writes to Windows; only in the test VM"]
fn registry_operations_round_trip_against_the_test_key() {
    if !in_vm() {
        eprintln!("skipped: set OSSI_VM=1 in the test VM");
        return;
    }
    let _com = ComScope::enter();
    let catalog = Catalog::embedded().unwrap();
    let scan = ossi_engine::scan::scan(&catalog, |_| {}).unwrap();
    let mut sys = SystemOps::new(&scan.profile);
    sys.ensure_writable().expect("run elevated");
    for op in ops() {
        round_trip(&mut sys, &op);
    }
}

/// One test-only tweak around a single operation, so a round trip does not
/// depend on whether the planner would offer it on this machine.
fn single(op: &str) -> Operation {
    let text = format!(
        r#"
[[tweak]]
id = "test.vm.single"
tier = "optimized"
group = "performance"
costs = []
evidence = "A"
effect = "documented"
reboot = "none"
lifecycle = "candidate"
sources = ["https://learn.microsoft.com/"]

[[tweak.op]]
{op}
"#
    );
    let catalog = Catalog::parse(&[("gaming", &text)]).unwrap();
    catalog.get("test.vm.single").unwrap().ops[0].clone()
}

/// Write, read back, restore and read again for every place the operation
/// reads, timing each step (05 §14, every operation type).
fn round_trip_any(sys: &mut SystemOps<'_>, label: &str, op: &Operation) {
    let reads = sys.read(op).unwrap();
    assert!(
        !reads.is_empty(),
        "{label}: nothing to write on this machine"
    );
    for read in reads {
        assert!(!op.matches(&read), "{label}: already as wanted, {read:?}");
        let (before, created) = sys.snapshot(op, &read.target).unwrap();
        let started = std::time::Instant::now();
        sys.write(op, &read.target).unwrap();
        let wrote = started.elapsed();
        let after = sys
            .read(op)
            .unwrap()
            .into_iter()
            .find(|r| r.target == read.target)
            .unwrap();
        assert!(op.matches(&after), "{label}: read back {after:?}");
        let snapshot = OpSnapshot {
            op: 0,
            kind: op.kind().into(),
            target: read.target.clone(),
            before: before.clone(),
            written: op.desired(),
            created,
        };
        let started = std::time::Instant::now();
        let fallback = sys.restore(op, &snapshot).unwrap();
        let restored_in = started.elapsed();
        let (now, _) = sys.snapshot(op, &read.target).unwrap();
        assert!(op.restored(&before, &now), "{label}: restored to {now:?}");
        eprintln!(
            "{label}: {:?} -> {:?} -> {now:?}; write {wrote:?}, restore {restored_in:?}, fallback {fallback:?}",
            read.current, after.current
        );
    }
}

#[test]
#[ignore = "writes to Windows; only in the test VM"]
fn every_other_operation_type_round_trips() {
    if !in_vm() {
        eprintln!("skipped: set OSSI_VM=1 in the test VM");
        return;
    }
    let _com = ComScope::enter();
    let catalog = Catalog::embedded().unwrap();
    let scan = ossi_engine::scan::scan(&catalog, |_| {}).unwrap();
    let mut sys = SystemOps::new(&scan.profile);
    sys.ensure_writable().expect("run elevated");
    let mut ops = vec![
        (
            "power_mode",
            single("type = \"power_mode\"\nsource = \"ac\"\nmode = \"best_performance\""),
        ),
        (
            "power_scheme",
            catalog.get("power.plan.performance").unwrap().ops[0].clone(),
        ),
        (
            "scheduled_task",
            single(
                r#"type = "scheduled_task"
path = '\Microsoft\Windows\Defrag\ScheduledDefrag'
enabled = false"#,
            ),
        ),
        (
            "optional_feature",
            single("type = \"optional_feature\"\nname = \"TelnetClient\"\nenabled = true"),
        ),
    ];
    if let Ok(volume) = std::env::var("OSSI_VM_TRIM") {
        ops.push((
            "volume_setting",
            single(&format!(
                "type = \"volume_setting\"\nsetting = \"delete_notify\"\nfilesystem = \"ntfs\"\nenabled = {volume}"
            )),
        ));
    }
    if let (Ok(keyword), Ok(value)) = (
        std::env::var("OSSI_VM_NET_KEYWORD"),
        std::env::var("OSSI_VM_NET_VALUE"),
    ) {
        ops.push((
            "device_setting",
            single(&format!(
                "type = \"device_setting\"\nclass = \"net\"\nkeyword = \"{keyword}\"\nvalue = \"{value}\""
            )),
        ));
    }
    let only = std::env::var("OSSI_VM_ONLY").ok();
    for (label, op) in &ops {
        if only.as_deref().is_some_and(|o| o != *label) {
            continue;
        }
        round_trip_any(&mut sys, label, op);
    }
}

const PROCESSOR: &str = "54533251-82be-4824-96c1-47b60b740d00";
const IDLE_DISABLE: &str = "5d76a2ca-e8c0-402f-a133-2158492d58ad";
const PCI_EXPRESS: &str = "501a4d13-42af-4429-9fd1-a8218c268e20";
const LINK_STATE: &str = "ee12f906-d277-404b-b6da-e5fa1a576df5";
const SLEEP: &str = "238c9fa8-0aad-41ed-83f4-97be242c8f20";
const SLEEP_AFTER: &str = "29f6c1db-86da-48c5-9fdb-f2b67b1f44da";
const HIGH_PERFORMANCE: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";

fn run(program: &str, args: &[&str]) -> String {
    let out = std::process::Command::new(program)
        .args(args)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{program} {args:?}: {text}");
    text
}

/// The last hexadecimal number on the first line containing `label`.
fn hex_after(text: &str, label: &str) -> u32 {
    let line = text.lines().find(|l| l.contains(label)).unwrap();
    u32::from_str_radix(line.rsplit("0x").next().unwrap().trim(), 16).unwrap()
}

/// What a plan has for a setting, plugged in and on battery.
fn indices(scheme: &str, subgroup: &str, setting: &str) -> (u32, u32) {
    let text = run("powercfg", &["/qh", scheme, subgroup, setting]);
    (
        hex_after(&text, "Current AC Power Setting Index"),
        hex_after(&text, "Current DC Power Setting Index"),
    )
}

fn set_indices(scheme: &str, subgroup: &str, setting: &str, (ac, dc): (u32, u32)) {
    for (flag, value) in [("/setacvalueindex", ac), ("/setdcvalueindex", dc)] {
        run(
            "powercfg",
            &[flag, scheme, subgroup, setting, &value.to_string()],
        );
    }
}

/// Windows' own value for High performance, the one "Restore default
/// settings for this plan" uses.
fn windows_value(subgroup: &str, setting: &str) -> (u32, u32) {
    let key = format!(
        r"HKLM\SYSTEM\CurrentControlSet\Control\Power\PowerSettings\{subgroup}\{setting}\DefaultPowerSchemeValues\{HIGH_PERFORMANCE}"
    );
    let text = run("reg", &["query", &key]);
    (
        hex_after(&text, "ACSettingIndex"),
        hex_after(&text, "DCSettingIndex"),
    )
}

/// 03 §4.1: our plan gets Windows' own processor and PCI Express values even
/// when another program has changed High performance first. Outside the two
/// groups the copy is kept. A change to our plan afterwards counts as not
/// applied until it is written again.
#[test]
#[ignore = "writes to Windows; only in the test VM"]
fn our_power_plan_takes_windows_values_not_what_high_performance_has() {
    if !in_vm() {
        eprintln!("skipped: set OSSI_VM=1 in the test VM");
        return;
    }
    let _com = ComScope::enter();
    let catalog = Catalog::embedded().unwrap();
    let scan = ossi_engine::scan::scan(&catalog, |_| {}).unwrap();
    let mut sys = SystemOps::new(&scan.profile);
    sys.ensure_writable().expect("run elevated");
    let op = catalog.get("power.plan.performance").unwrap().ops[0].clone();
    let Operation::PowerScheme { scheme, .. } = &op else {
        panic!("power.plan.performance is not a power plan");
    };

    // What another program could have left in High performance.
    let touched = [
        (PROCESSOR, IDLE_DISABLE, (1, 1)),
        (PCI_EXPRESS, LINK_STATE, (2, 2)),
        (SLEEP, SLEEP_AFTER, (600, 600)),
    ];
    let saved: Vec<_> = touched
        .iter()
        .map(|(g, s, _)| indices(HIGH_PERFORMANCE, g, s))
        .collect();
    for (g, s, value) in touched {
        set_indices(HIGH_PERFORMANCE, g, s, value);
    }

    let read = sys.read(&op).unwrap().remove(0);
    assert!(!op.matches(&read), "already as wanted: {read:?}");
    let (before, created) = sys.snapshot(&op, &read.target).unwrap();
    assert!(!created.is_empty(), "our plan should not exist yet");
    sys.write(&op, &read.target).unwrap();
    let after = sys.read(&op).unwrap().remove(0);
    assert!(op.matches(&after), "read back {after:?}");
    assert_eq!(indices(scheme, PROCESSOR, IDLE_DISABLE), (0, 0));
    assert_eq!(windows_value(PROCESSOR, IDLE_DISABLE), (0, 0));
    assert_eq!(
        indices(scheme, PCI_EXPRESS, LINK_STATE),
        windows_value(PCI_EXPRESS, LINK_STATE)
    );
    assert_eq!(indices(scheme, SLEEP, SLEEP_AFTER), (600, 600));

    set_indices(scheme, PROCESSOR, IDLE_DISABLE, (1, 1));
    let changed = sys.read(&op).unwrap().remove(0);
    assert_eq!(changed.current, OpValue::ChangedScheme(scheme.clone()));
    assert!(!op.matches(&changed));
    sys.write(&op, &read.target).unwrap();
    assert!(op.matches(&sys.read(&op).unwrap().remove(0)));
    assert_eq!(indices(scheme, PROCESSOR, IDLE_DISABLE), (0, 0));

    let snapshot = OpSnapshot {
        op: 0,
        kind: op.kind().into(),
        target: read.target.clone(),
        before: before.clone(),
        written: op.desired(),
        created,
    };
    assert_eq!(sys.restore(&op, &snapshot).unwrap(), None);
    let (now, _) = sys.snapshot(&op, &read.target).unwrap();
    assert!(op.restored(&before, &now), "restored to {now:?}");
    assert!(
        !run("powercfg", &["/list"])
            .to_ascii_lowercase()
            .contains(scheme.as_str()),
        "our plan is gone"
    );
    for ((g, s, _), value) in touched.iter().zip(saved) {
        set_indices(HIGH_PERFORMANCE, g, s, value);
    }
    eprintln!(
        "power plan: {:?} -> {:?} -> {now:?}",
        read.current, after.current
    );
}

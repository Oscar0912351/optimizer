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

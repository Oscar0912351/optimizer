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

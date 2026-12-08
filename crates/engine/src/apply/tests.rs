//! The tests in 05 §14 that do not need Windows: every rule of apply, undo
//! and cleanup against a fake system. The fake can fail an operation on
//! command, write a value that does not stick, and "kill the process" (a
//! panic) at the three places 05 §14 names.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use super::*;
use crate::catalog::ops::Hive;
use crate::profile::ProbeResult;
use crate::run::{RestoreOutcome, RunState};
use crate::state::tweak_states;

const SOURCE: &str = r#"sources = ["https://learn.microsoft.com/"]"#;

pub(crate) fn tweak(id: &str, tier: &str, extra: &str, ops: &[&str]) -> String {
    let mut text = format!(
        "[[tweak]]\nid = \"{id}\"\ntier = \"{tier}\"\ngroup = \"performance\"\nevidence = \"A\"\neffect = \"documented\"\nlifecycle = \"candidate\"\n{SOURCE}\n{extra}\n"
    );
    if !extra.contains("costs") {
        text.push_str("costs = []\n");
    }
    if !extra.contains("reboot") {
        text.push_str("reboot = \"none\"\n");
    }
    for op in ops {
        text.push_str(&format!("[[tweak.op]]\n{op}\n"));
    }
    text
}

pub(crate) fn reg(name: &str) -> String {
    format!("type = \"registry_value\"\nhive = \"machine\"\nkey = \"Test/Key\"\nname = \"{name}\"\nvalue = {{ dword = 1 }}")
}

/// `test.a` (one value), `test.b` (two values), `test.c` (requires `test.b`,
/// needs a restart) and `test.app` (removes a package).
pub(crate) fn catalog() -> Catalog {
    let text = [
        tweak("test.a", "optimized", "", &[&reg("A")]),
        tweak("test.b", "optimized", "", &[&reg("B1"), &reg("B2")]),
        tweak(
            "test.c",
            "allin",
            "requires = [\"test.b\"]\nreboot = \"required\"",
            &[&reg("C")],
        ),
        tweak(
            "test.app",
            "allin",
            "costs = [\"irreversible\"]",
            &["type = \"app_package\"\nfamily = \"Test.App_test\"\ninstalled = false"],
        ),
    ]
    .join("\n");
    Catalog::parse(&[("gaming", &text)]).unwrap()
}

#[derive(Default)]
pub(crate) struct Fake {
    pub(crate) values: BTreeMap<String, OpValue>,
    pub(crate) fail_write: BTreeSet<String>,
    pub(crate) fail_restore: BTreeSet<String>,
    pub(crate) written_back: BTreeSet<String>,
    /// "Kill the process" when this write (1-based) starts.
    pub(crate) die_on_write: Option<usize>,
    /// "Kill the process" at the first read after this many writes.
    pub(crate) die_on_read_after: Option<usize>,
    pub(crate) not_elevated: bool,
    pub(crate) writes: Vec<String>,
}

fn key_of(target: &Target) -> String {
    match target {
        Target::Registry { name, .. } => name.clone(),
        Target::AppPackage { family } => family.clone(),
        other => panic!("not in the fake: {other:?}"),
    }
}

impl Fake {
    fn with_package() -> Self {
        let mut fake = Fake::default();
        fake.values.insert(
            "Test.App_test".into(),
            OpValue::Package("Test.App_1.0.0.0_x64__test".into()),
        );
        fake
    }

    pub(crate) fn value(&self, name: &str) -> OpValue {
        self.values.get(name).cloned().unwrap_or(OpValue::Absent)
    }

    fn target(op: &Operation) -> Target {
        match op {
            Operation::RegistryValue {
                hive, key, name, ..
            } => Target::Registry {
                hive: *hive,
                key: key.clone(),
                name: name.clone(),
            },
            Operation::AppPackage { family, .. } => Target::AppPackage {
                family: family.clone(),
            },
            other => panic!("not in the fake: {other:?}"),
        }
    }
}

impl OpReader for Fake {
    fn read(&mut self, op: &Operation) -> ProbeResult<Vec<OpRead>> {
        if self
            .die_on_read_after
            .is_some_and(|n| self.writes.len() >= n)
        {
            panic!("process killed between writing and verifying");
        }
        let target = Fake::target(op);
        Ok(vec![OpRead {
            current: self.value(&key_of(&target)),
            target,
            default: None,
        }])
    }
}

impl OpSystem for Fake {
    fn ensure_writable(&self) -> Result<(), ApplyError> {
        if self.not_elevated {
            Err(ApplyError::NotElevated)
        } else {
            Ok(())
        }
    }

    fn snapshot(
        &mut self,
        _op: &Operation,
        target: &Target,
    ) -> Result<(OpValue, Vec<Created>), OpFailure> {
        Ok((self.value(&key_of(target)), Vec::new()))
    }

    fn write(&mut self, op: &Operation, target: &Target) -> Result<(), OpFailure> {
        let key = key_of(target);
        if self.die_on_write == Some(self.writes.len() + 1) {
            panic!("process killed before writing {key}");
        }
        if self.fail_write.contains(&key) {
            return Err(OpFailure::new(FailReason::AccessDenied, 5, "access denied"));
        }
        self.writes.push(key.clone());
        if !self.written_back.contains(&key) {
            self.values.insert(key, op.desired());
        }
        Ok(())
    }

    fn restore(
        &mut self,
        op: &Operation,
        snapshot: &OpSnapshot,
    ) -> Result<Option<OpValue>, OpFailure> {
        let key = key_of(&snapshot.target);
        if op.is_irreversible() {
            return Err(OpFailure::new(
                FailReason::NotRestorable,
                0,
                "cannot be undone",
            ));
        }
        if self.fail_restore.contains(&key) {
            return Err(OpFailure::new(FailReason::AccessDenied, 5, "access denied"));
        }
        self.values.insert(key, snapshot.before.clone());
        Ok(None)
    }
}

#[derive(Default)]
pub(crate) struct Points {
    begun: Vec<String>,
    ended: u32,
}

impl RestorePoints for Points {
    fn begin(&mut self, description: &str) -> RestorePoint {
        self.begun.push(description.to_owned());
        RestorePoint {
            outcome: RestoreOutcome::Created,
            sequence: Some(self.begun.len() as i64),
            created_at: None,
            code: None,
            duration_ms: None,
        }
    }

    fn end(&mut self, _point: &RestorePoint) {
        self.ended += 1;
    }
}

pub(crate) struct TempStore {
    pub(crate) path: PathBuf,
    pub(crate) store: Store,
}

impl Drop for TempStore {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub(crate) fn temp_store() -> TempStore {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!(
        "ossi-apply-test-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&path);
    TempStore {
        store: Store::unchecked(path.clone()),
        path,
    }
}

pub(crate) fn profile() -> SystemProfile {
    serde_json::from_str(include_str!("../../tests/profiles/amd_desktop.json")).unwrap()
}

pub(crate) fn scan(catalog: &Catalog, fake: &mut Fake) -> ScanResult {
    let profile = profile();
    ScanResult {
        scan_id: "test".into(),
        catalog_version: catalog.version,
        duration_ms: 0,
        states: tweak_states(&profile, catalog, fake),
        profile,
    }
}

pub(crate) fn run_plan(
    temp: &TempStore,
    catalog: &Catalog,
    fake: &mut Fake,
    kind: PlanKind,
    excluded: &[&str],
) -> Result<Run, ApplyError> {
    let scan = scan(catalog, fake);
    let excluded: Vec<String> = excluded.iter().map(|s| s.to_string()).collect();
    apply(
        &temp.store,
        catalog,
        fake,
        &mut Points::default(),
        &scan,
        kind,
        &excluded,
        &Cancel::new(),
        |_| {},
    )
}

pub(crate) fn status(run: &Run, tweak: &str) -> ItemStatus {
    run.items
        .iter()
        .find(|i| i.tweak == tweak)
        .map(|i| i.status.clone())
        .expect("tweak in run")
}

pub(crate) fn stored(temp: &TempStore, id: &str) -> Run {
    temp.store.run(id).unwrap().expect("run on disk")
}

#[test]
fn a_plan_is_snapshotted_written_verified_and_saved() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let scan = scan(&catalog, &mut fake);
    let mut points = Points::default();
    let mut progress = Vec::new();
    let run = apply(
        &temp.store,
        &catalog,
        &mut fake,
        &mut points,
        &scan,
        PlanKind::Optimized,
        &[],
        &Cancel::new(),
        |update| match update {
            ApplyUpdate::Started(run) => assert_eq!(run.items.len(), 2),
            ApplyUpdate::Progress(p) if p.status != ItemStatus::Writing => {
                progress.push(p.tweak.clone())
            }
            ApplyUpdate::Progress(_) => {}
        },
    )
    .unwrap();

    assert_eq!(run.state, RunState::Completed);
    assert_eq!(status(&run, "test.a"), ItemStatus::Applied);
    assert_eq!(status(&run, "test.b"), ItemStatus::Applied);
    assert_eq!(fake.value("B2"), OpValue::Dword(1));
    let snapshot = run.items[1].snapshot.as_ref().unwrap();
    assert_eq!(snapshot.ops.len(), 2);
    assert_eq!(snapshot.ops[0].before, OpValue::Absent);
    assert_eq!(snapshot.ops[0].written, OpValue::Dword(1));
    assert_eq!(points.begun, ["OSSI Optimizer - Optimized"]);
    assert_eq!(points.ended, 1);
    assert_eq!(progress, ["test.a", "test.b"]);
    assert_eq!(stored(&temp, &run.id), run);
}

#[test]
fn the_dry_run_writes_nothing_and_creates_no_run() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::with_package();
    let scan = scan(&catalog, &mut fake);
    let dry = dry_run(
        Some(&temp.store),
        &catalog,
        &mut fake,
        &scan,
        PlanKind::AllIn,
        &[],
    )
    .unwrap();
    assert!(fake.writes.is_empty());
    assert!(temp.store.runs().unwrap().is_empty());
    let order: Vec<&str> = dry.items.iter().map(|i| i.tweak.as_str()).collect();
    // Irreversible last (05 §6), `test.c` after the tweak it requires.
    assert_eq!(order, ["test.a", "test.b", "test.c", "test.app"]);
    match &dry.items[1].outcome {
        DryOutcome::Write(changes) => assert_eq!(changes.len(), 2),
        other => panic!("expected writes, got {other:?}"),
    }
}

#[test]
fn the_engine_refuses_to_write_without_elevation() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake {
        not_elevated: true,
        ..Fake::default()
    };
    let result = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]);
    assert_eq!(result, Err(ApplyError::NotElevated));
    assert!(fake.writes.is_empty());
    assert!(temp.store.runs().unwrap().is_empty());
}

#[test]
fn only_one_apply_runs_at_a_time() {
    let temp = temp_store();
    let catalog = catalog();
    let _held = temp.store.lock().unwrap();
    let result = run_plan(
        &temp,
        &catalog,
        &mut Fake::default(),
        PlanKind::Optimized,
        &[],
    );
    assert_eq!(
        result,
        Err(ApplyError::Store {
            store: StoreError::Busy
        })
    );
}

#[test]
fn a_scan_from_another_catalogue_is_refused() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let mut scan = scan(&catalog, &mut fake);
    scan.catalog_version += 1;
    let result = apply(
        &temp.store,
        &catalog,
        &mut fake,
        &mut Points::default(),
        &scan,
        PlanKind::Optimized,
        &[],
        &Cancel::new(),
        |_| {},
    );
    assert!(matches!(result, Err(ApplyError::StaleScan { .. })));
}

#[test]
fn deselecting_something_outside_the_plan_is_refused() {
    let temp = temp_store();
    let result = run_plan(
        &temp,
        &catalog(),
        &mut Fake::default(),
        PlanKind::Optimized,
        &["test.c"],
    );
    assert_eq!(
        result,
        Err(ApplyError::NotInPlan {
            id: "test.c".into()
        })
    );
}

#[test]
fn a_failing_operation_rolls_back_its_tweak_and_the_plan_goes_on() {
    let temp = temp_store();
    let mut fake = Fake::default();
    fake.fail_write.insert("B2".into());
    let run = run_plan(&temp, &catalog(), &mut fake, PlanKind::AllIn, &[]).unwrap();

    assert_eq!(status(&run, "test.a"), ItemStatus::Applied);
    assert_eq!(status(&run, "test.b"), ItemStatus::Failed);
    let error = run.items[1].error.as_ref().unwrap();
    assert_eq!((error.op, error.phase), (1, OpPhase::Write));
    assert_eq!(error.reason, FailReason::AccessDenied);
    // B1 was written, then restored to absent.
    assert_eq!(fake.value("B1"), OpValue::Absent);
    // `test.c` requires `test.b` (05 §7.3).
    assert_eq!(
        status(&run, "test.c"),
        ItemStatus::Skipped(SkipCause::RequiresFailed("test.b".into()))
    );
}

#[test]
fn a_value_that_does_not_stick_is_a_failure_not_a_success() {
    let temp = temp_store();
    let mut fake = Fake::default();
    fake.written_back.insert("A".into());
    let run = run_plan(&temp, &catalog(), &mut fake, PlanKind::Optimized, &[]).unwrap();
    assert_eq!(status(&run, "test.a"), ItemStatus::Failed);
    let error = run.items[0].error.as_ref().unwrap();
    assert_eq!(
        (error.phase, error.reason),
        (OpPhase::Verify, FailReason::WrittenBack)
    );
}

#[test]
fn a_failing_rollback_stops_the_run() {
    let temp = temp_store();
    let mut fake = Fake::with_package();
    fake.fail_write.insert("B2".into());
    fake.fail_restore.insert("B1".into());
    let catalog = catalog();
    let run = run_plan(&temp, &catalog, &mut fake, PlanKind::AllIn, &[]).unwrap();
    assert_eq!(status(&run, "test.b"), ItemStatus::FailedNotRestored);
    let error = run.items[1].error.as_ref().unwrap();
    assert_eq!((error.op, error.phase), (0, OpPhase::Restore));
    assert_eq!(status(&run, "test.c"), ItemStatus::Cancelled);
    assert_eq!(status(&run, "test.app"), ItemStatus::Cancelled);
    assert_eq!(
        fake.value("Test.App_test"),
        Fake::with_package().value("Test.App_test")
    );
}

#[test]
fn a_cancelled_run_leaves_the_rest_untouched() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let scan = scan(&catalog, &mut fake);
    let cancel = Cancel::new();
    cancel.cancel();
    let run = apply(
        &temp.store,
        &catalog,
        &mut fake,
        &mut Points::default(),
        &scan,
        PlanKind::Optimized,
        &[],
        &cancel,
        |_| {},
    )
    .unwrap();
    assert!(run.items.iter().all(|i| i.status == ItemStatus::Cancelled));
    assert!(fake.writes.is_empty());
}

/// Runs `test.b` alone and "kills the process" where the fake says.
fn interrupted(fake: &mut Fake) -> (TempStore, Catalog, String) {
    let temp = temp_store();
    let catalog = catalog();
    let scan = scan(&catalog, fake);
    let result = catch_unwind(AssertUnwindSafe(|| {
        apply(
            &temp.store,
            &catalog,
            fake,
            &mut Points::default(),
            &scan,
            PlanKind::Optimized,
            &["test.a".to_owned()],
            &Cancel::new(),
            |_| {},
        )
    }));
    assert!(result.is_err(), "the fake should have killed the run");
    let id = temp.store.runs().unwrap()[0].id.clone();
    (temp, catalog, id)
}

fn cleaned_up(temp: &TempStore, catalog: &Catalog, fake: &mut Fake, id: &str) -> Run {
    fake.die_on_write = None;
    fake.die_on_read_after = None;
    let closed = recover(&temp.store, catalog, fake, &mut Points::default()).unwrap();
    assert_eq!(closed, [id]);
    let run = stored(temp, id);
    assert_eq!(run.state, RunState::Interrupted);
    run
}

#[test]
fn killed_between_snapshot_and_write_is_restored_as_failed() {
    let mut fake = Fake {
        die_on_write: Some(1),
        ..Fake::default()
    };
    let (temp, catalog, id) = interrupted(&mut fake);
    assert_eq!(stored(&temp, &id).items[0].status, ItemStatus::Writing);
    let run = cleaned_up(&temp, &catalog, &mut fake, &id);
    assert_eq!(run.items[0].status, ItemStatus::Failed);
    assert_eq!(
        run.items[0].error.as_ref().unwrap().reason,
        FailReason::Interrupted
    );
    assert_eq!(fake.value("B1"), OpValue::Absent);
}

#[test]
fn killed_between_two_operations_restores_the_first() {
    let mut fake = Fake {
        die_on_write: Some(2),
        ..Fake::default()
    };
    let (temp, catalog, id) = interrupted(&mut fake);
    assert_eq!(fake.value("B1"), OpValue::Dword(1));
    let run = cleaned_up(&temp, &catalog, &mut fake, &id);
    assert_eq!(run.items[0].status, ItemStatus::Failed);
    assert_eq!(fake.value("B1"), OpValue::Absent);
    assert_eq!(fake.value("B2"), OpValue::Absent);
}

#[test]
fn killed_between_writing_and_verifying_is_confirmed() {
    let mut fake = Fake {
        die_on_read_after: Some(2),
        ..Fake::default()
    };
    let (temp, catalog, id) = interrupted(&mut fake);
    let run = cleaned_up(&temp, &catalog, &mut fake, &id);
    assert_eq!(run.items[0].status, ItemStatus::Applied);
    assert_eq!(fake.value("B2"), OpValue::Dword(1));
}

#[test]
fn cleanup_runs_before_the_next_apply() {
    let mut fake = Fake {
        die_on_write: Some(2),
        ..Fake::default()
    };
    let (temp, catalog, id) = interrupted(&mut fake);
    fake.die_on_write = None;
    let next = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]).unwrap();
    assert_eq!(stored(&temp, &id).state, RunState::Interrupted);
    assert_eq!(status(&next, "test.b"), ItemStatus::Applied);
}

#[test]
fn undo_restores_the_original_and_releases_ownership() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    fake.values.insert("A".into(), OpValue::Dword(0));
    let run = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]).unwrap();

    let report = undo(&temp.store, &catalog, &mut fake, &run.id, None, false).unwrap();
    let statuses: Vec<(&str, UndoStatus)> = report
        .items
        .iter()
        .map(|i| (i.tweak.as_str(), i.status))
        .collect();
    // Newest first.
    assert_eq!(
        statuses,
        [
            ("test.b", UndoStatus::Restored),
            ("test.a", UndoStatus::Restored)
        ]
    );
    assert_eq!(fake.value("A"), OpValue::Dword(0));
    assert_eq!(fake.value("B1"), OpValue::Absent);
    // Undoing a whole run does not deselect (B33).
    assert!(temp.store.preferences().unwrap().excluded.is_empty());
    // Nothing is owned any more.
    let again = undo(&temp.store, &catalog, &mut fake, &run.id, None, false).unwrap();
    assert!(again.items.is_empty());
}

#[test]
fn undoing_one_tweak_deselects_it_from_then_on() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let run = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]).unwrap();
    let only = ["test.a".to_owned()];
    let report = undo(
        &temp.store,
        &catalog,
        &mut fake,
        &run.id,
        Some(&only),
        false,
    )
    .unwrap();
    assert_eq!(report.items.len(), 1);
    assert_eq!(fake.value("B1"), OpValue::Dword(1));
    assert!(temp
        .store
        .preferences()
        .unwrap()
        .excluded
        .contains("test.a"));
    // The next plan leaves it out.
    let scan = scan(&catalog, &mut fake);
    let plans = planner::build_plans(&scan, &catalog, &temp.store.preferences().unwrap());
    let item = plans
        .optimized
        .items
        .iter()
        .find(|i| i.tweak == "test.a")
        .unwrap();
    assert!(!item.selected);
}

#[test]
fn a_value_changed_by_something_else_is_not_touched() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let run = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]).unwrap();
    fake.values.insert("A".into(), OpValue::Dword(7));

    let report = undo(&temp.store, &catalog, &mut fake, &run.id, None, false).unwrap();
    let a = report.items.iter().find(|i| i.tweak == "test.a").unwrap();
    assert_eq!(a.status, UndoStatus::Drifted);
    assert_eq!(fake.value("A"), OpValue::Dword(7));

    // "Restore original anyway", for that one tweak only.
    let only = ["test.a".to_owned()];
    assert_eq!(
        undo(&temp.store, &catalog, &mut fake, &run.id, None, true),
        Err(ApplyError::ForceNeedsOneTweak)
    );
    let forced = undo(&temp.store, &catalog, &mut fake, &run.id, Some(&only), true).unwrap();
    assert_eq!(forced.items[0].status, UndoStatus::Restored);
    assert_eq!(fake.value("A"), OpValue::Absent);
}

#[test]
fn ownership_follows_the_four_cases() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    // Not owned and already as wanted: left alone, never owned.
    fake.values.insert("B1".into(), OpValue::Dword(1));
    fake.values.insert("B2".into(), OpValue::Dword(1));
    let first_scan = scan(&catalog, &mut fake);
    let first = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]).unwrap();
    assert!(first.items.iter().all(|i| i.tweak != "test.b"));

    // Owned and as written: nothing happens, also with the old scan.
    let second = apply(
        &temp.store,
        &catalog,
        &mut fake,
        &mut Points::default(),
        &first_scan,
        PlanKind::Optimized,
        &[],
        &Cancel::new(),
        |_| {},
    )
    .unwrap();
    assert_eq!(
        status(&second, "test.a"),
        ItemStatus::Skipped(SkipCause::AlreadySet)
    );

    // Owned, but changed by something else: the old ownership closes and
    // the new value becomes the original.
    fake.values.insert("A".into(), OpValue::Dword(5));
    let third = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]).unwrap();
    assert_eq!(status(&third, "test.a"), ItemStatus::Applied);
    let closed = stored(&temp, &first.id);
    assert_eq!(closed.undo[0].status, UndoStatus::ChangedByOthers);

    let report = undo_all(&temp.store, &catalog, &mut fake).unwrap();
    assert_eq!(report.items.len(), 1);
    assert_eq!(report.items[0].run, third.id);
    assert_eq!(fake.value("A"), OpValue::Dword(5));
    assert_eq!(fake.value("B1"), OpValue::Dword(1));
}

#[test]
fn undo_all_goes_newest_first_and_keeps_deselections() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let older = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &["test.b"]).unwrap();
    let newer = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]).unwrap();
    let report = undo_all(&temp.store, &catalog, &mut fake).unwrap();
    let runs: Vec<&str> = report.items.iter().map(|i| i.run.as_str()).collect();
    assert_eq!(runs, [newer.id.as_str(), older.id.as_str()]);
    assert_eq!(fake.value("A"), OpValue::Absent);
    assert!(temp.store.preferences().unwrap().excluded.is_empty());
}

#[test]
fn what_cannot_be_undone_comes_last_and_says_so() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::with_package();
    let run = run_plan(&temp, &catalog, &mut fake, PlanKind::AllIn, &[]).unwrap();
    assert_eq!(run.items.last().unwrap().tweak, "test.app");
    assert_eq!(run.items.last().unwrap().phase, 3);
    assert_eq!(fake.value("Test.App_test"), OpValue::Absent);
    let report = undo(&temp.store, &catalog, &mut fake, &run.id, None, false).unwrap();
    let app = report.items.iter().find(|i| i.tweak == "test.app").unwrap();
    assert_eq!(app.status, UndoStatus::NotRestorable);
}

#[test]
fn a_run_waiting_for_a_restart_blocks_the_next_until_undone() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let run = run_plan(&temp, &catalog, &mut fake, PlanKind::AllIn, &[]).unwrap();
    assert_eq!(status(&run, "test.c"), ItemStatus::PendingReboot);
    assert_eq!(run.state, RunState::PendingReboot);

    fake.values.insert("A".into(), OpValue::Dword(9));
    let blocked = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]);
    assert_eq!(
        blocked,
        Err(ApplyError::PendingReboot {
            run: run.id.clone()
        })
    );

    let report = undo(&temp.store, &catalog, &mut fake, &run.id, None, false).unwrap();
    assert_eq!(report.reboot, Reboot::Required);
    assert_eq!(stored(&temp, &run.id).state, RunState::Completed);
    assert!(run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]).is_ok());
}

#[test]
fn a_changed_operation_under_the_same_id_is_never_restored() {
    let temp = temp_store();
    let mut fake = Fake::default();
    let run = run_plan(
        &temp,
        &catalog(),
        &mut fake,
        PlanKind::Optimized,
        &["test.b"],
    )
    .unwrap();
    let changed = Catalog::parse(&[(
        "gaming",
        &tweak("test.a", "optimized", "", &[&reg("Other")]),
    )])
    .unwrap();
    let report = undo(&temp.store, &changed, &mut fake, &run.id, None, false).unwrap();
    assert_eq!(report.items[0].status, UndoStatus::Failed);
    assert_eq!(
        report.items[0].error.as_ref().unwrap().reason,
        FailReason::CatalogChanged
    );
    assert_eq!(fake.value("A"), OpValue::Dword(1));
}

#[test]
fn the_history_lists_runs_newest_first() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let older = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &["test.b"]).unwrap();
    let newer = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]).unwrap();
    let history = history(&temp.store).unwrap();
    assert_eq!(history[0].id, newer.id);
    assert_eq!(history[1].id, older.id);
    assert_eq!(history[0].applied, 1);
    assert_eq!(history[1].restore_point, Some(RestoreOutcome::Created));
}

#[test]
fn a_data_folder_made_by_an_ordinary_user_is_refused() {
    let temp = temp_store();
    let result = Store::check_at(&temp.path);
    assert!(
        matches!(result, Err(StoreError::NotTrusted { .. })),
        "{result:?}"
    );
}

#[test]
fn the_registry_hive_of_a_test_target_is_kept() {
    // Guards the fake: targets carry the hive the catalogue gives.
    let catalog = catalog();
    let op = &catalog.get("test.a").unwrap().ops[0];
    assert!(matches!(
        Fake::target(op),
        Target::Registry {
            hive: Hive::Machine,
            ..
        }
    ));
}

#[test]
fn owned_lists_what_undo_can_restore_until_it_is_undone() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let run = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]).unwrap();
    let all = owned(&temp.store.runs().unwrap(), &catalog);
    assert_eq!(all[&run.id].undoable, ["test.a", "test.b"]);
    assert!(all[&run.id].irreversible.is_empty());
    let report = report(&temp.store, &catalog, &run.id).unwrap().unwrap();
    assert_eq!(report.owned, all[&run.id]);
    assert!(report.comparisons.is_none());

    undo_all(&temp.store, &catalog, &mut fake).unwrap();
    assert!(owned(&temp.store.runs().unwrap(), &catalog).is_empty());
    let history = overview(&temp.store, &catalog).unwrap();
    assert_eq!(history.runs.len(), 1);
    assert!(history.owned.is_empty());
}

#[test]
fn the_after_measurement_needs_a_before_and_a_finished_run() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let mut run = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]).unwrap();
    assert_eq!(after(&run), After::Nothing);

    let at = OffsetDateTime::now_utc();
    run.measurements.before = Some(Measurement::skipped(Phase::Before, at));
    assert_eq!(after(&run), After::Nothing);

    let mut before = Measurement::skipped(Phase::Before, at);
    before.status = crate::measure::MeasureStatus::Ok;
    run.measurements.before = Some(before);
    assert_eq!(
        after(&run),
        After::Measure {
            settle: crate::measure::Settle::Seconds(10),
            since: None
        }
    );

    run.items[0].status = ItemStatus::PendingSignOut;
    assert_eq!(after(&run), After::Nothing);

    run.items[0].status = ItemStatus::Applied;
    run.confirmed_at = Some(at);
    assert_eq!(
        after(&run),
        After::Measure {
            settle: crate::measure::Settle::Uptime,
            since: run.finished_at
        }
    );

    run.measurements.after = Some(Measurement::skipped(Phase::After, at));
    assert_eq!(after(&run), After::Nothing);

    run.measurements.after = None;
    run.undo.push(UndoRecord {
        at,
        tweak: run.items[0].tweak.clone(),
        status: UndoStatus::Restored,
        released: vec![0],
        error: None,
    });
    assert_eq!(
        after(&run),
        After::Nothing,
        "an undone run is not measured after"
    );
}

//! The rules of 05 §8 that do not need Windows: confirming after the
//! restart, the one-time task and tidying it away, against the fake system
//! from the apply tests and a fake machine.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

use super::*;
use crate::apply::tests::{profile, reg, run_plan, status, stored, temp_store, tweak, Fake};
use crate::apply::{undo, undo_all};
use crate::catalog::OpValue;
use crate::planner::PlanKind;
use crate::profile::Probe;

/// `test.a` (applies at once), `test.r` (needs a restart and shows it works
/// when Memory Integrity no longer runs), `test.s` (needs a sign-out).
fn catalog() -> Catalog {
    let text = [
        tweak("test.a", "optimized", "", &[&reg("A")]),
        tweak(
            "test.r",
            "allin",
            "reboot = \"required\"\neffective_when = \"not security.memory_integrity_running\"",
            &[&reg("R1"), &reg("R2")],
        ),
        tweak("test.s", "allin", "reboot = \"sign_out\"", &[&reg("S")]),
    ]
    .join("\n");
    Catalog::parse(&[("gaming", &text)]).unwrap()
}

struct FakeMachine {
    kernel: OffsetDateTime,
    started: ProbeResult<bool>,
    signed_in: ProbeResult<OffsetDateTime>,
}

impl FakeMachine {
    /// Nothing has happened since the run.
    fn before() -> Self {
        let long_ago = OffsetDateTime::now_utc() - Duration::days(1);
        Self {
            kernel: long_ago,
            started: Ok(false),
            signed_in: Ok(long_ago),
        }
    }

    /// A full restart after the run.
    fn restarted() -> Self {
        let now = OffsetDateTime::now_utc() + Duration::seconds(5);
        Self {
            kernel: now,
            started: Ok(true),
            signed_in: Ok(now),
        }
    }
}

impl Machine for FakeMachine {
    fn kernel_started_at(&mut self) -> OffsetDateTime {
        self.kernel
    }

    fn started_since(&mut self, _since: OffsetDateTime) -> ProbeResult<bool> {
        self.started.clone()
    }

    fn signed_in_at(&mut self) -> ProbeResult<OffsetDateTime> {
        self.signed_in.clone()
    }
}

#[derive(Default)]
struct FakeReopener {
    task: Option<(String, OffsetDateTime)>,
    refuse: Option<Refusal>,
    fail_remove: bool,
}

impl Reopener for FakeReopener {
    fn schedule(&mut self, run: &str, expires: OffsetDateTime) -> Result<(), Refusal> {
        if let Some(refusal) = self.refuse.clone() {
            return Err(refusal);
        }
        self.task = Some((run.to_owned(), expires));
        Ok(())
    }

    fn remove(&mut self) -> Result<bool, String> {
        if self.fail_remove {
            return Err("access denied".into());
        }
        Ok(self.task.take().is_some())
    }
}

fn all_in(temp: &crate::apply::tests::TempStore, catalog: &Catalog, fake: &mut Fake) -> Run {
    let run = run_plan(temp, catalog, fake, PlanKind::AllIn, &[]).unwrap();
    assert_eq!(run.state, RunState::PendingReboot);
    assert_eq!(status(&run, "test.r"), ItemStatus::PendingReboot);
    assert_eq!(status(&run, "test.s"), ItemStatus::PendingSignOut);
    run
}

#[test]
fn before_the_restart_nothing_changes() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let run = all_in(&temp, &catalog, &mut fake);
    let done = confirm(
        &temp.store,
        &catalog,
        &mut fake,
        &mut FakeMachine::before(),
        &profile(),
        &run.id,
    )
    .unwrap();
    assert_eq!(done.restart, Restart::Waiting);
    assert!(done.changes.is_empty());
    assert_eq!(stored(&temp, &run.id).state, RunState::PendingReboot);
    assert_eq!(stored(&temp, &run.id).confirmed_at, None);
}

#[test]
fn shutting_down_with_fast_startup_is_not_a_restart() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let run = all_in(&temp, &catalog, &mut fake);
    let mut machine = FakeMachine::before();
    machine.started = Ok(true);
    machine.signed_in = Ok(OffsetDateTime::now_utc() + Duration::seconds(5));
    let done = confirm(
        &temp.store,
        &catalog,
        &mut fake,
        &mut machine,
        &profile(),
        &run.id,
    )
    .unwrap();
    assert_eq!(done.restart, Restart::NotFull);
    assert_eq!(status(&done.run, "test.r"), ItemStatus::PendingReboot);
    // Signing in again is enough for what only needs a sign-out.
    assert_eq!(status(&done.run, "test.s"), ItemStatus::Applied);
    assert_eq!(done.run.state, RunState::PendingReboot);
}

#[test]
fn a_clock_set_forward_is_not_a_restart() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let run = all_in(&temp, &catalog, &mut fake);
    let mut machine = FakeMachine::restarted();
    machine.started = Ok(false);
    let done = confirm(
        &temp.store,
        &catalog,
        &mut fake,
        &mut machine,
        &profile(),
        &run.id,
    )
    .unwrap();
    assert_eq!(done.restart, Restart::Waiting);
    assert_eq!(status(&done.run, "test.r"), ItemStatus::PendingReboot);
}

#[test]
fn after_a_full_restart_pending_becomes_applied_and_the_run_closes() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let run = all_in(&temp, &catalog, &mut fake);
    let done = confirm(
        &temp.store,
        &catalog,
        &mut fake,
        &mut FakeMachine::restarted(),
        &profile(),
        &run.id,
    )
    .unwrap();
    assert_eq!(done.restart, Restart::Done);
    assert_eq!(status(&done.run, "test.r"), ItemStatus::Applied);
    assert_eq!(status(&done.run, "test.s"), ItemStatus::Applied);
    assert_eq!(status(&done.run, "test.a"), ItemStatus::Applied);
    assert_eq!(done.changes.len(), 2);
    let saved = stored(&temp, &run.id);
    assert_eq!(saved.state, RunState::Completed);
    assert!(saved.confirmed_at.is_some());
    // The next run may start now.
    fake.values.insert("A".into(), OpValue::Dword(9));
    assert!(run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]).is_ok());
}

#[test]
fn a_change_written_back_during_the_restart_is_reverted_and_let_go() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let run = all_in(&temp, &catalog, &mut fake);
    // A policy writes R2 back during the restart; R1 still stands.
    fake.values.insert("R2".into(), OpValue::Dword(7));
    let done = confirm(
        &temp.store,
        &catalog,
        &mut fake,
        &mut FakeMachine::restarted(),
        &profile(),
        &run.id,
    )
    .unwrap();
    assert_eq!(status(&done.run, "test.r"), ItemStatus::Reverted);
    assert_eq!(done.run.state, RunState::Completed);
    assert_eq!(fake.value("R2"), OpValue::Dword(7));

    // Undo restores what still stands as written and leaves R2 alone.
    undo_all(&temp.store, &catalog, &mut fake).unwrap();
    assert_eq!(fake.value("R1"), OpValue::Absent);
    assert_eq!(fake.value("R2"), OpValue::Dword(7));
}

#[test]
fn a_change_that_does_not_work_after_the_restart_says_so_and_can_be_undone() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let run = all_in(&temp, &catalog, &mut fake);
    let mut after = profile();
    after.security.memory_integrity_running = Probe::Known(true);
    let done = confirm(
        &temp.store,
        &catalog,
        &mut fake,
        &mut FakeMachine::restarted(),
        &after,
        &run.id,
    )
    .unwrap();
    assert_eq!(status(&done.run, "test.r"), ItemStatus::NotEffective);
    assert_eq!(done.run.summary().not_effective, 1);
    let report = undo(&temp.store, &catalog, &mut fake, &run.id, None, false).unwrap();
    let r = report.items.iter().find(|i| i.tweak == "test.r").unwrap();
    assert_eq!(r.status, UndoStatus::RestoredPendingReboot);
    assert_eq!(fake.value("R1"), OpValue::Absent);
}

#[test]
fn an_unknown_effect_falls_back_to_the_read_back_after_a_full_restart() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let run = all_in(&temp, &catalog, &mut fake);
    let mut after = profile();
    after.security.memory_integrity_running = Probe::Unknown(UnknownReason::NeedsElevation);
    let done = confirm(
        &temp.store,
        &catalog,
        &mut fake,
        &mut FakeMachine::restarted(),
        &after,
        &run.id,
    )
    .unwrap();
    assert_eq!(status(&done.run, "test.r"), ItemStatus::Applied);
}

#[test]
fn only_a_run_that_exists_is_confirmed() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    all_in(&temp, &catalog, &mut fake);
    let result = confirm(
        &temp.store,
        &catalog,
        &mut fake,
        &mut FakeMachine::restarted(),
        &profile(),
        "0000000000000000",
    );
    assert_eq!(
        result.map(|_| ()),
        Err(ApplyError::UnknownRun {
            id: "0000000000000000".into()
        })
    );
}

#[test]
fn the_waiting_run_is_found_until_it_is_confirmed() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    assert_eq!(waiting(&temp.store).unwrap(), None);
    let run = all_in(&temp, &catalog, &mut fake);
    assert_eq!(
        waiting(&temp.store).unwrap().map(|r| r.id),
        Some(run.id.clone())
    );
    assert_eq!(needs(&run), Reboot::Required);
    confirm(
        &temp.store,
        &catalog,
        &mut fake,
        &mut FakeMachine::restarted(),
        &profile(),
        &run.id,
    )
    .unwrap();
    assert_eq!(waiting(&temp.store).unwrap(), None);
}

#[test]
fn the_task_is_scheduled_for_seven_days_and_removed_after_the_restart() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let mut reopener = FakeReopener::default();
    let run = all_in(&temp, &catalog, &mut fake);
    let reopen = set_reopen(&temp.store, &mut reopener, &run.id, true).unwrap();
    assert_eq!(reopen.state, ReopenState::Scheduled);
    let (task_run, expires) = reopener.task.clone().unwrap();
    assert_eq!(task_run, run.id);
    assert_eq!(Some(expires), reopen.expires_at);
    assert_eq!((expires - reopen.at).whole_days(), REOPEN_DAYS);

    // Opening the app before the restart keeps the task.
    confirm(
        &temp.store,
        &catalog,
        &mut fake,
        &mut FakeMachine::before(),
        &profile(),
        &run.id,
    )
    .unwrap();
    tidy(&temp.store, &mut reopener).unwrap();
    assert!(reopener.task.is_some());

    confirm(
        &temp.store,
        &catalog,
        &mut fake,
        &mut FakeMachine::restarted(),
        &profile(),
        &run.id,
    )
    .unwrap();
    tidy(&temp.store, &mut reopener).unwrap();
    assert!(reopener.task.is_none());
    let saved = stored(&temp, &run.id);
    assert_eq!(saved.reopen.unwrap().state, ReopenState::Removed);
}

#[test]
fn undoing_the_waiting_run_removes_the_task() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let mut reopener = FakeReopener::default();
    let run = all_in(&temp, &catalog, &mut fake);
    set_reopen(&temp.store, &mut reopener, &run.id, true).unwrap();
    undo(&temp.store, &catalog, &mut fake, &run.id, None, false).unwrap();
    tidy(&temp.store, &mut reopener).unwrap();
    assert!(reopener.task.is_none());
    assert_eq!(
        stored(&temp, &run.id).reopen.unwrap().state,
        ReopenState::Removed
    );
}

#[test]
fn the_user_can_turn_the_task_off_and_a_refusal_is_kept() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let run = all_in(&temp, &catalog, &mut fake);

    let mut reopener = FakeReopener::default();
    set_reopen(&temp.store, &mut reopener, &run.id, true).unwrap();
    let off = set_reopen(&temp.store, &mut reopener, &run.id, false).unwrap();
    assert_eq!(off.state, ReopenState::TurnedOff);
    assert!(reopener.task.is_none());

    let mut other = FakeReopener {
        refuse: Some(Refusal {
            state: ReopenState::OtherAccount,
            detail: "UAC was approved with another account".into(),
        }),
        ..FakeReopener::default()
    };
    let refused = set_reopen(&temp.store, &mut other, &run.id, true).unwrap();
    assert_eq!(refused.state, ReopenState::OtherAccount);
    assert!(other.task.is_none());
    // Nothing is lost: the run still waits and is confirmed when the user
    // opens the app (05 §8.2).
    assert_eq!(stored(&temp, &run.id).state, RunState::PendingReboot);
    let done = confirm(
        &temp.store,
        &catalog,
        &mut fake,
        &mut FakeMachine::restarted(),
        &profile(),
        &run.id,
    )
    .unwrap();
    assert_eq!(done.run.state, RunState::Completed);
}

#[test]
fn a_run_that_does_not_wait_gets_no_task() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let run = run_plan(&temp, &catalog, &mut fake, PlanKind::Optimized, &[]).unwrap();
    assert_eq!(run.state, RunState::Completed);
    let mut reopener = FakeReopener::default();
    assert_eq!(
        set_reopen(&temp.store, &mut reopener, &run.id, true),
        Err(ApplyError::NotWaitingForRestart { run: run.id })
    );
    assert!(reopener.task.is_none());
}

#[test]
fn a_task_that_cannot_be_removed_is_reported() {
    let temp = temp_store();
    let catalog = catalog();
    let mut fake = Fake::default();
    let mut reopener = FakeReopener::default();
    let run = all_in(&temp, &catalog, &mut fake);
    set_reopen(&temp.store, &mut reopener, &run.id, true).unwrap();
    undo(&temp.store, &catalog, &mut fake, &run.id, None, false).unwrap();
    reopener.fail_remove = true;
    tidy(&temp.store, &mut reopener).unwrap();
    let reopen = stored(&temp, &run.id).reopen.unwrap();
    assert_eq!(reopen.state, ReopenState::Failed);
    assert_eq!(reopen.detail.as_deref(), Some("access denied"));
}

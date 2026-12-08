//! After apply (05 §8): the one-time task that opens the app after the
//! restart (B31, 05 §8.2), the restart itself (05 §8.1), and confirming a
//! run once Windows has started again (05 §8.3).
//!
//! Windows is reached through `Machine` and `Reopener` here and `OpSystem`
//! for the values, so every rule is tested against a fake.

mod windows;

pub use self::windows::{restart_now, sign_out_now, RestartError, WindowsMachine, WindowsReopener};

use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};

use crate::apply::{
    checked, log_error, owned_by_item, ownership, recover_locked, status_after, ApplyError,
    Context, NoPoints, OpSystem,
};
use crate::catalog::{Catalog, Context as Conditions, OpRead, Reboot, Truth, Tweak};
use crate::profile::{ProbeResult, SystemProfile, UnknownReason};
use crate::run::{
    ItemStatus, OpSnapshot, Reopen, ReopenState, Run, RunState, UndoRecord, UndoStatus,
};
use crate::store::Store;

/// The task deletes itself after this, whether it ran or not (05 §8.2).
pub const REOPEN_DAYS: i64 = 7;

/// What the engine needs to know about how and when Windows started.
pub trait Machine {
    /// When the running kernel started. Fast startup and resume continue
    /// the old kernel, so this only moves with a full boot, or when the
    /// clock is changed.
    fn kernel_started_at(&mut self) -> OffsetDateTime;
    /// Whether Windows started in any way after `since`, fast startup and
    /// resume from hibernation included.
    fn started_since(&mut self, since: OffsetDateTime) -> ProbeResult<bool>;
    /// When the signed-in user signed in to this session.
    fn signed_in_at(&mut self) -> ProbeResult<OffsetDateTime>;
}

/// The one-time task (B31).
pub trait Reopener {
    /// Creates the task for a run, or says why it is not created.
    fn schedule(&mut self, run: &str, expires: OffsetDateTime) -> Result<(), Refusal>;
    /// Removes the task. `false` when there was none.
    fn remove(&mut self) -> Result<bool, String>;
}

/// Why the task was not created.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub state: ReopenState,
    pub detail: String,
}

/// Whether the machine has restarted since the run finished (05 §8.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "restart", rename_all = "snake_case")]
pub enum Restart {
    /// A full boot since the run finished.
    Done,
    /// Windows was shut down and started with fast startup, or resumed,
    /// which does not finish the changes. Only a restart does (05 §8.1).
    NotFull,
    /// Windows has not started since.
    Waiting,
    /// The event log could not be read, and the kernel has not restarted.
    Unknown { reason: UnknownReason },
}

/// One item whose status changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
// The name only tells it apart from the plan's Change in TypeScript.
#[serde(rename = "StatusChange")]
pub struct Change {
    pub tweak: String,
    pub from: ItemStatus,
    pub to: ItemStatus,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Confirmation {
    pub restart: Restart,
    pub changes: Vec<Change>,
    pub run: Run,
}

/// What reading a tweak's owned operations back found.
struct Reading {
    /// Snapshot operations that no longer stand as written.
    changed: Vec<usize>,
    in_progress: bool,
}

fn read_back(
    sys: &mut impl OpSystem,
    tweak: &Tweak,
    snaps: &[OpSnapshot],
    owned: &[usize],
) -> Result<Reading, UnknownReason> {
    let mut reads: Vec<(usize, Vec<OpRead>)> = Vec::new();
    let mut reading = Reading {
        changed: Vec::new(),
        in_progress: false,
    };
    for (snap, &o) in snaps.iter().zip(owned) {
        let op = &tweak.ops[snap.op];
        if !reads.iter().any(|(index, _)| *index == snap.op) {
            reads.push((snap.op, sys.read(op)?));
        }
        let key = snap.target.place_key();
        let found = reads
            .iter()
            .find(|(index, _)| *index == snap.op)
            .and_then(|(_, r)| r.iter().find(|read| read.target.place_key() == key));
        match found {
            Some(read) if op.matches(read) => {}
            Some(_) if sys.in_progress(op, &snap.target) => reading.in_progress = true,
            _ => reading.changed.push(o),
        }
    }
    Ok(reading)
}

/// `PendingReboot` after a full boot: `Applied` when the scan shows the
/// change works, or the tweak has no way to show it (05 §7.2).
fn effect(tweak: &Tweak, conditions: &Conditions) -> ItemStatus {
    match tweak
        .effective_when
        .as_ref()
        .map_or(Truth::True, |c| c.eval(conditions))
    {
        Truth::True => ItemStatus::Applied,
        Truth::False => {
            log::warn!(
                "confirm: {} is written but does not work after the restart",
                tweak.id
            );
            ItemStatus::NotEffective
        }
        Truth::Unknown(reason) => {
            log::warn!(
                "confirm: whether {} works cannot be read ({reason}); its setting reads back after a full restart",
                tweak.id
            );
            ItemStatus::Applied
        }
    }
}

/// Reads a run again after the restart or sign-out it waited for (05 §8.3).
/// Everything the run still owns is read, not only what waited:
///
/// - What no longer stands as written gets `Reverted`, and the app lets go
///   of those operations (05 §5.2). Nothing is applied again.
/// - `PendingReboot` becomes `Applied` after a full boot, or `NotEffective`
///   when the scan in `profile` shows it does not work.
/// - `PendingSignOut` becomes `Applied` once the user has signed in again.
/// - `InProgress` moves on once Windows has finished.
///
/// Before the restart nothing changes, and the run keeps waiting. `profile`
/// must come from a scan taken now.
pub fn confirm(
    store: &Store,
    catalog: &Catalog,
    sys: &mut impl OpSystem,
    machine: &mut impl Machine,
    profile: &SystemProfile,
    run_id: &str,
) -> Result<Confirmation, ApplyError> {
    sys.ensure_writable()?;
    let _lock = store.lock()?;
    recover_locked(&mut Context {
        store,
        catalog,
        sys: &mut *sys,
        points: None::<&mut NoPoints>,
    })?;
    let mut runs = store.runs()?;
    let r = runs
        .iter()
        .position(|run| run.id == run_id)
        .ok_or_else(|| ApplyError::UnknownRun {
            id: run_id.to_owned(),
        })?;
    let finished = runs[r].finished_at.unwrap_or(runs[r].started_at);
    // The kernel's start is derived from the clock, so a clock set forward
    // moves it too. A start Windows logged after the run must agree.
    let kernel_restarted = machine.kernel_started_at() > finished;
    let restart = match (kernel_restarted, machine.started_since(finished)) {
        (true, Ok(true)) => Restart::Done,
        (true, Err(reason)) => {
            log::info!(
                "confirm: the event log cannot be read ({reason}); the kernel has restarted"
            );
            Restart::Done
        }
        (true, Ok(false)) => {
            log::warn!("confirm: the kernel seems to have restarted, but Windows logged no start; the clock was probably changed");
            Restart::Waiting
        }
        (false, Ok(true)) => Restart::NotFull,
        (false, Ok(false)) => Restart::Waiting,
        (false, Err(reason)) => Restart::Unknown { reason },
    };
    let restarted = restart == Restart::Done;
    let signed_in_again = restarted
        || match machine.signed_in_at() {
            Ok(at) => at > finished,
            Err(reason) => {
                log::info!("confirm: the sign-in time cannot be read: {reason}");
                false
            }
        };
    let settle = |tweak: &Tweak, in_progress: bool| match status_after(tweak, in_progress) {
        ItemStatus::PendingReboot if restarted => effect(tweak, &Conditions::new(profile)),
        ItemStatus::PendingSignOut if signed_in_again => ItemStatus::Applied,
        other => other,
    };

    let now = OffsetDateTime::now_utc();
    let mut changes = Vec::new();
    for (i, owned) in owned_by_item(&ownership(&runs), r) {
        let item = runs[r].items[i].clone();
        if !(item.status == ItemStatus::Applied || item.status.is_pending()) {
            continue;
        }
        let Some(tweak) = catalog.get(&item.tweak) else {
            log::warn!("confirm: {} is not in the catalogue", item.tweak);
            continue;
        };
        let Some(snapshot) = &item.snapshot else {
            continue;
        };
        let snaps: Vec<OpSnapshot> = owned
            .iter()
            .filter_map(|&o| snapshot.ops.get(o).cloned())
            .collect();
        if let Err(error) = checked(tweak, &snaps) {
            log_error(&item.tweak, &error);
            continue;
        }
        let reading = match read_back(sys, tweak, &snaps, &owned) {
            Ok(reading) => reading,
            Err(reason) => {
                log::warn!("confirm: {} cannot be read: {reason}", item.tweak);
                continue;
            }
        };
        let to = if !reading.changed.is_empty() {
            log::warn!(
                "confirm: {} was changed back by Windows or another program",
                item.tweak
            );
            runs[r].undo.push(UndoRecord {
                at: now,
                tweak: item.tweak.clone(),
                status: UndoStatus::ChangedByOthers,
                released: reading.changed,
                error: None,
            });
            ItemStatus::Reverted
        } else if item.status == ItemStatus::Applied {
            ItemStatus::Applied
        } else {
            settle(tweak, reading.in_progress)
        };
        if to != item.status {
            changes.push(Change {
                tweak: item.tweak.clone(),
                from: item.status.clone(),
                to: to.clone(),
            });
            runs[r].items[i].status = to;
        }
    }

    let run = &mut runs[r];
    if run.state == RunState::PendingReboot
        && !run
            .items
            .iter()
            .any(|i| i.status == ItemStatus::PendingReboot)
    {
        run.state = RunState::Completed;
        if restarted {
            run.confirmed_at = Some(now);
        }
    }
    store.save_run(run)?;
    Ok(Confirmation {
        restart,
        changes,
        run: run.clone(),
    })
}

/// The newest run that still waits for something: a restart, a sign-out or
/// Windows finishing (05 §8.3). This is what the app confirms when it opens.
pub fn waiting(store: &Store) -> Result<Option<Run>, ApplyError> {
    Ok(store
        .runs()?
        .into_iter()
        .rev()
        .find(|run| run.items.iter().any(|i| i.status.is_pending())))
}

/// Turns the one-time task for a run waiting for a restart on or off
/// (01 §6 `set_reopen_after_restart`). On is what apply does by default when
/// a run ends with `PendingReboot`. Why there is no task is saved in the run.
pub fn set_reopen(
    store: &Store,
    reopener: &mut impl Reopener,
    run_id: &str,
    on: bool,
) -> Result<Reopen, ApplyError> {
    let _lock = store.lock()?;
    let mut run = store.run(run_id)?.ok_or_else(|| ApplyError::UnknownRun {
        id: run_id.to_owned(),
    })?;
    if run.state != RunState::PendingReboot {
        return Err(ApplyError::NotWaitingForRestart {
            run: run_id.to_owned(),
        });
    }
    let now = OffsetDateTime::now_utc();
    let reopen = |state, expires_at, detail| Reopen {
        state,
        at: now,
        expires_at,
        detail,
    };
    let result = if on {
        let expires = now + Duration::days(REOPEN_DAYS);
        match reopener.schedule(run_id, expires) {
            Ok(()) => reopen(ReopenState::Scheduled, Some(expires), None),
            Err(refusal) => {
                log::warn!(
                    "reopen: no task for run {run_id}: {}; the user opens the app after the restart",
                    refusal.detail
                );
                reopen(refusal.state, None, Some(refusal.detail))
            }
        }
    } else {
        match reopener.remove() {
            Ok(_) => reopen(ReopenState::TurnedOff, None, None),
            Err(detail) => {
                log::warn!("reopen: the task could not be removed: {detail}");
                reopen(ReopenState::Failed, None, Some(detail))
            }
        }
    };
    run.reopen = Some(result.clone());
    store.save_run(&run)?;
    Ok(result)
}

/// Removes the task once no run waits for a restart any more: after the
/// restart, or because the run was undone (05 §8.2). Safe to call any time.
pub fn tidy(store: &Store, reopener: &mut impl Reopener) -> Result<(), ApplyError> {
    let _lock = store.lock()?;
    let runs = store.runs()?;
    if runs.iter().any(|r| r.state == RunState::PendingReboot) {
        return Ok(());
    }
    let removed = reopener.remove();
    let now = OffsetDateTime::now_utc();
    for mut run in runs {
        let Some(previous) = run
            .reopen
            .clone()
            .filter(|o| o.state == ReopenState::Scheduled)
        else {
            continue;
        };
        run.reopen = Some(match &removed {
            Ok(existed) => Reopen {
                state: ReopenState::Removed,
                at: now,
                expires_at: previous.expires_at,
                detail: (!existed).then(|| "the task was already gone".to_owned()),
            },
            Err(detail) => Reopen {
                state: ReopenState::Failed,
                at: now,
                expires_at: previous.expires_at,
                detail: Some(detail.clone()),
            },
        });
        store.save_run(&run)?;
    }
    if let Err(detail) = removed {
        log::warn!("reopen: the task could not be removed: {detail}");
    }
    Ok(())
}

/// The strongest restart a run still needs.
pub fn needs(run: &Run) -> Reboot {
    run.items
        .iter()
        .map(|i| match i.status {
            ItemStatus::PendingReboot => Reboot::Required,
            ItemStatus::PendingSignOut => Reboot::SignOut,
            _ => Reboot::None,
        })
        .max()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;

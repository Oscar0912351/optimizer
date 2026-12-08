//! Apply (05): checks, restore point, then for each tweak read again,
//! snapshot, write, verify by reading back, and roll back on failure.
//! Cleanup after an interruption, the dry run and the history live here too;
//! undo is in `undo`.
//!
//! The engine talks to Windows only through `OpSystem` and `RestorePoints`,
//! so every rule here is tested against a fake system (05 §14).

mod undo;

pub(crate) use undo::{owned_by_item, NoPoints};

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

pub use undo::{undo, undo_all, UndoItem, UndoReport};

use crate::catalog::{Catalog, Cost, OpRead, OpValue, Operation, Reboot, Target, Tweak};
use crate::measure::{Cancel, Measurement, Phase};
use crate::ops::OpReader;
use crate::planner::{self, Plan, PlanError, PlanItem, PlanKind};
use crate::profile::{Probe, RebootReason, SystemProfile, UnknownReason};
use crate::run::{
    new_run_id, Created, FailReason, ItemStatus, OpError, OpPhase, OpSnapshot, RestorePoint, Run,
    RunItem, RunState, RunSummary, SkipCause, Snapshot, UndoRecord, UndoStatus, RUN_SCHEMA,
};
use crate::scan::ScanResult;
use crate::store::{Store, StoreError};

/// Why one operation failed, as Windows said it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpFailure {
    pub reason: FailReason,
    pub code: u32,
    pub message: String,
}

impl OpFailure {
    pub fn new(reason: FailReason, code: u32, message: impl Into<String>) -> Self {
        Self {
            reason,
            code,
            message: message.into(),
        }
    }

    fn at(self, op: usize, phase: OpPhase) -> OpError {
        OpError {
            op,
            phase,
            code: self.code,
            reason: self.reason,
            message: self.message,
        }
    }
}

/// Reading and writing the places the catalogue describes (01 §3.2).
pub trait OpSystem: OpReader {
    /// The engine refuses to write when this fails (01 §5).
    fn ensure_writable(&self) -> Result<(), ApplyError>;
    /// The raw value at one place, as restore writes it back, and what a
    /// write would create there (05 §5.1).
    fn snapshot(
        &mut self,
        op: &Operation,
        target: &Target,
    ) -> Result<(OpValue, Vec<Created>), OpFailure>;
    fn write(&mut self, op: &Operation, target: &Target) -> Result<(), OpFailure>;
    /// Writes the snapshot's value back and removes what the write created.
    /// Returns the value it came back to when it had to use another one
    /// (05 §9: a power plan that no longer exists becomes Balanced).
    fn restore(
        &mut self,
        op: &Operation,
        snapshot: &OpSnapshot,
    ) -> Result<Option<OpValue>, OpFailure>;
    /// Windows is still working on a written change, such as decryption
    /// (05 §7.2 `InProgress`).
    fn in_progress(&mut self, _op: &Operation, _target: &Target) -> bool {
        false
    }
}

/// Windows' restore points (05 §4).
pub trait RestorePoints {
    fn begin(&mut self, description: &str) -> RestorePoint;
    fn end(&mut self, point: &RestorePoint);
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ApplyError {
    #[error("the engine only writes when it runs elevated")]
    NotElevated,
    #[error("{store}")]
    Store { store: StoreError },
    #[error("the scan is from catalogue version {scan}, this build has {catalog}; scan again")]
    StaleScan { scan: u32, catalog: u32 },
    #[error("run {run} is waiting for a restart; restart or undo it first")]
    PendingReboot { run: String },
    #[error("`{id}` is not in the plan")]
    NotInPlan { id: String },
    #[error("there is no run {id}")]
    UnknownRun { id: String },
    #[error("`{id}` is not in run {run}")]
    NotInRun { run: String, id: String },
    #[error("\"Restore original anyway\" applies to one tweak at a time")]
    ForceNeedsOneTweak,
    #[error("run {run} is not waiting for a restart")]
    NotWaitingForRestart { run: String },
}

impl From<StoreError> for ApplyError {
    fn from(store: StoreError) -> Self {
        ApplyError::Store { store }
    }
}

impl From<PlanError> for ApplyError {
    fn from(error: PlanError) -> Self {
        match error {
            PlanError::NotInPlan { id } => ApplyError::NotInPlan { id },
        }
    }
}

/// Shown before confirming; neither stops the run (05 §3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "warning", rename_all = "snake_case")]
pub enum Warning {
    /// Windows waits for a restart of its own.
    RebootPending { reasons: Vec<RebootReason> },
    /// A domain, Entra ID or MDM can write changes back.
    Managed,
}

pub fn warnings(profile: &SystemProfile) -> Vec<Warning> {
    let env = &profile.environment;
    let mut warnings = Vec::new();
    if let Probe::Known(reasons) = &env.reboot_pending {
        if !reasons.is_empty() {
            warnings.push(Warning::RebootPending {
                reasons: reasons.clone(),
            });
        }
    }
    if [&env.domain_joined, &env.entra_joined, &env.mdm_enrolled]
        .iter()
        .any(|p| matches!(p, Probe::Known(true)))
    {
        warnings.push(Warning::Managed);
    }
    warnings
}

/// Sent when a tweak starts (`Writing`) and when it ends (01 §6
/// `apply://progress`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ApplyProgress {
    pub run: String,
    pub tweak: String,
    /// 1-based.
    pub index: u32,
    pub total: u32,
    pub status: ItemStatus,
}

/// What `apply` reports while it runs.
#[derive(Debug, Clone, Copy)]
pub enum ApplyUpdate<'a> {
    /// The run is saved with every item pending, before the restore point,
    /// so the UI can show the whole list in the order it is applied.
    Started(&'a Run),
    Progress(&'a ApplyProgress),
}

/// 05 §6: 1 what can be undone, 2 long-running, 3 what cannot be undone.
fn phase_of(tweak: &Tweak) -> u8 {
    if tweak
        .ops
        .iter()
        .any(|op| matches!(op, Operation::DiskEncryption { .. }))
    {
        2
    } else if tweak.costs.contains(&Cost::Irreversible) {
        3
    } else {
        1
    }
}

/// The plan's items in the order they are applied: by phase, then catalogue
/// order, with every required tweak before the tweak that needs it.
fn ordered<'a>(plan: &'a Plan, catalog: &'a Catalog) -> Vec<(&'a PlanItem, &'a Tweak)> {
    let mut items: Vec<(&PlanItem, &Tweak)> = plan
        .items
        .iter()
        .filter_map(|item| catalog.get(&item.tweak).map(|tweak| (item, tweak)))
        .collect();
    items.sort_by_key(|(_, tweak)| phase_of(tweak));
    let mut moved = true;
    let mut guard = items.len() * items.len() + 1;
    while moved && guard > 0 {
        moved = false;
        guard -= 1;
        for i in 0..items.len() {
            let late = items[i].1.requires.iter().find_map(|q| {
                items
                    .iter()
                    .rposition(|(_, t)| &t.id == q)
                    .filter(|&j| j > i)
            });
            if let Some(j) = late {
                let item = items.remove(i);
                items.insert(j, item);
                moved = true;
                break;
            }
        }
    }
    items
}

/// Every operation of a tweak read now, with its index in the catalogue.
fn read_all(
    reader: &mut impl OpReader,
    tweak: &Tweak,
) -> Result<Vec<(usize, OpRead)>, UnknownReason> {
    let mut reads = Vec::new();
    for (index, op) in tweak.ops.iter().enumerate() {
        reads.extend(reader.read(op)?.into_iter().map(|read| (index, read)));
    }
    Ok(reads)
}

/// What to write for a tweak now: only what does not stand as wanted (04 §4),
/// and only places the confirmed plan showed.
fn to_write<'a>(
    tweak: &'a Tweak,
    item: &PlanItem,
    reads: &'a [(usize, OpRead)],
) -> Vec<(usize, &'a OpRead)> {
    let shown: BTreeSet<String> = item.changes.iter().map(|c| c.target.place_key()).collect();
    reads
        .iter()
        .filter(|(index, read)| {
            !tweak.ops[*index].matches(read) && shown.contains(&read.target.place_key())
        })
        .map(|(index, read)| (*index, read))
        .collect()
}

/// An operation the app owns: which run, item and snapshot operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Owner {
    pub run: usize,
    pub item: usize,
    pub op: usize,
}

/// Ownership computed from the runs (05 §5.2): the newest snapshot of each
/// place, unless an undo record or a later run has released it.
pub(crate) fn ownership(runs: &[Run]) -> BTreeMap<String, Owner> {
    let mut owners = BTreeMap::new();
    for (r, run) in runs.iter().enumerate() {
        for (i, item) in run.items.iter().enumerate() {
            let Some(snapshot) = item.snapshot.as_ref().filter(|_| item.status.owns()) else {
                continue;
            };
            for (o, op) in snapshot.ops.iter().enumerate() {
                owners.insert(
                    op.target.place_key(),
                    Owner {
                        run: r,
                        item: i,
                        op: o,
                    },
                );
            }
        }
    }
    for (r, run) in runs.iter().enumerate() {
        for record in &run.undo {
            let Some(i) = run.items.iter().position(|item| item.tweak == record.tweak) else {
                continue;
            };
            let Some(snapshot) = &run.items[i].snapshot else {
                continue;
            };
            for &o in &record.released {
                if let Some(op) = snapshot.ops.get(o) {
                    let key = op.target.place_key();
                    if owners.get(&key)
                        == Some(&Owner {
                            run: r,
                            item: i,
                            op: o,
                        })
                    {
                        owners.remove(&key);
                    }
                }
            }
        }
    }
    owners
}

/// Reads back every written operation (05 §7.2). `Ok(true)` when Windows is
/// still working on one of them.
fn verify(sys: &mut impl OpSystem, tweak: &Tweak, ops: &[OpSnapshot]) -> Result<bool, OpError> {
    let mut reads: BTreeMap<usize, Vec<OpRead>> = BTreeMap::new();
    let mut in_progress = false;
    for snap in ops {
        let op = &tweak.ops[snap.op];
        if let Entry::Vacant(slot) = reads.entry(snap.op) {
            slot.insert(sys.read(op).map_err(|reason| {
                OpFailure::new(FailReason::Unreadable, 0, reason.to_string())
                    .at(snap.op, OpPhase::Verify)
            })?);
        }
        let key = snap.target.place_key();
        let found = reads
            .get(&snap.op)
            .and_then(|r| r.iter().find(|read| read.target.place_key() == key));
        match found {
            Some(read) if op.matches(read) => {}
            Some(_) if sys.in_progress(op, &snap.target) => in_progress = true,
            Some(read) => {
                return Err(OpFailure::new(
                    FailReason::WrittenBack,
                    0,
                    format!("reads back as {:?}", read.current),
                )
                .at(snap.op, OpPhase::Verify))
            }
            None => {
                return Err(OpFailure::new(
                    FailReason::NotFound,
                    0,
                    "the place is gone after writing",
                )
                .at(snap.op, OpPhase::Verify))
            }
        }
    }
    Ok(in_progress)
}

/// Restores operations in reverse order and reads each back (05 §7.3).
fn rollback(sys: &mut impl OpSystem, tweak: &Tweak, ops: &[OpSnapshot]) -> Result<(), OpError> {
    for snap in ops.iter().rev() {
        let op = &tweak.ops[snap.op];
        let expected = sys
            .restore(op, snap)
            .map_err(|f| f.at(snap.op, OpPhase::Restore))?
            .unwrap_or_else(|| snap.before.clone());
        let (now, _) = sys
            .snapshot(op, &snap.target)
            .map_err(|f| f.at(snap.op, OpPhase::Restore))?;
        if !op.restored(&expected, &now) {
            return Err(OpFailure::new(
                FailReason::WrittenBack,
                0,
                format!("reads back as {now:?} after restoring {expected:?}"),
            )
            .at(snap.op, OpPhase::Restore));
        }
    }
    Ok(())
}

pub(crate) fn status_after(tweak: &Tweak, in_progress: bool) -> ItemStatus {
    match (in_progress, tweak.reboot) {
        (true, _) => ItemStatus::InProgress,
        (false, Reboot::Required) => ItemStatus::PendingReboot,
        (false, Reboot::SignOut) => ItemStatus::PendingSignOut,
        (false, Reboot::None) => ItemStatus::Applied,
    }
}

/// The snapshot's operations, checked against the catalogue: same index,
/// same type, same place (05 §5.3, §11).
pub(crate) fn checked<'a>(
    tweak: &Tweak,
    ops: &'a [OpSnapshot],
) -> Result<&'a [OpSnapshot], OpError> {
    for snap in ops {
        let fits = tweak
            .ops
            .get(snap.op)
            .is_some_and(|op| op.kind() == snap.kind && op.owns_target(&snap.target));
        if !fits {
            return Err(OpFailure::new(
                FailReason::CatalogChanged,
                0,
                format!(
                    "operation {} of {} is not the one in the snapshot",
                    snap.op, tweak.id
                ),
            )
            .at(snap.op, OpPhase::Restore));
        }
    }
    Ok(ops)
}

pub(crate) fn log_error(tweak: &str, error: &OpError) {
    log::error!(
        "apply: {tweak} operation {} failed in {:?}: {:?} ({:#010x}) {}",
        error.op,
        error.phase,
        error.reason,
        error.code,
        error.message
    );
}

pub(crate) struct Context<'a, S, P> {
    pub(crate) store: &'a Store,
    pub(crate) catalog: &'a Catalog,
    pub(crate) sys: &'a mut S,
    pub(crate) points: Option<&'a mut P>,
}

/// Steps 1–5 of 05 §7.1 for one tweak. Returns `false` when the run must
/// stop because a rollback failed.
fn apply_one<S: OpSystem, P: RestorePoints>(
    cx: &mut Context<'_, S, P>,
    runs: &mut [Run],
    owners: &mut BTreeMap<String, Owner>,
    run: &mut Run,
    index: usize,
    item: &PlanItem,
    tweak: &Tweak,
) -> Result<bool, ApplyError> {
    let reads = match read_all(cx.sys, tweak) {
        Ok(reads) => reads,
        Err(reason) => {
            log::warn!("apply: {} skipped, it cannot be read: {reason}", tweak.id);
            run.items[index].status = ItemStatus::Skipped(SkipCause::Unknown(reason));
            return Ok(true);
        }
    };
    let pending = to_write(tweak, item, &reads);
    if pending.is_empty() {
        run.items[index].status = ItemStatus::Skipped(SkipCause::AlreadySet);
        return Ok(true);
    }

    // 05 §5.2: owned by an earlier run, but changed by something else since.
    // That ownership closes; the value now becomes the new original.
    for (_, read) in &pending {
        if let Some(owner) = owners.remove(&read.target.place_key()) {
            let earlier = &mut runs[owner.run];
            let tweak_id = earlier.items[owner.item].tweak.clone();
            earlier.undo.push(UndoRecord {
                at: OffsetDateTime::now_utc(),
                tweak: tweak_id,
                status: UndoStatus::ChangedByOthers,
                released: vec![owner.op],
                error: None,
            });
            cx.store.save_run(earlier)?;
        }
    }

    let mut ops = Vec::new();
    for (op_index, read) in &pending {
        let op = &tweak.ops[*op_index];
        match cx.sys.snapshot(op, &read.target) {
            Ok((before, created)) => ops.push(OpSnapshot {
                op: *op_index,
                kind: op.kind().to_owned(),
                target: read.target.clone(),
                before,
                written: op.desired(),
                created,
            }),
            Err(failure) => {
                log::warn!(
                    "apply: {} skipped, its snapshot failed: {}",
                    tweak.id,
                    failure.message
                );
                run.items[index].status =
                    ItemStatus::Skipped(SkipCause::Unknown(UnknownReason::Failed(failure.message)));
                return Ok(true);
            }
        }
    }
    // 05 §2: the snapshot is on disk before the first write.
    run.items[index].snapshot = Some(Snapshot {
        taken_at: OffsetDateTime::now_utc(),
        ops: ops.clone(),
    });
    run.items[index].status = ItemStatus::Writing;
    cx.store.save_run(run)?;

    let mut attempted = 0;
    let mut failure = None;
    for snap in &ops {
        attempted += 1;
        if let Err(f) = cx.sys.write(&tweak.ops[snap.op], &snap.target) {
            failure = Some(f.at(snap.op, OpPhase::Write));
            break;
        }
    }
    let outcome = match failure {
        Some(error) => Err(error),
        None => verify(cx.sys, tweak, &ops),
    };
    let item_state = &mut run.items[index];
    let mut go_on = true;
    match outcome {
        Ok(in_progress) => item_state.status = status_after(tweak, in_progress),
        Err(error) => {
            log_error(&tweak.id, &error);
            match rollback(cx.sys, tweak, &ops[..attempted]) {
                Ok(()) => {
                    item_state.status = ItemStatus::Failed;
                    item_state.error = Some(error);
                }
                Err(restore) => {
                    log_error(&tweak.id, &restore);
                    item_state.status = ItemStatus::FailedNotRestored;
                    item_state.error = Some(restore);
                    go_on = false;
                }
            }
        }
    }
    cx.store.save_run(run)?;
    Ok(go_on)
}

/// Applies the chosen plan (05). The plan is built again from the scan the
/// user saw (04 §12), with exactly the given deselections.
#[allow(clippy::too_many_arguments)]
pub fn apply(
    store: &Store,
    catalog: &Catalog,
    sys: &mut impl OpSystem,
    points: &mut impl RestorePoints,
    scan: &ScanResult,
    kind: PlanKind,
    excluded: &[String],
    cancel: &Cancel,
    mut on_update: impl FnMut(ApplyUpdate<'_>),
) -> Result<Run, ApplyError> {
    sys.ensure_writable()?;
    let _lock = store.lock()?;
    let mut cx = Context {
        store,
        catalog,
        sys,
        points: Some(points),
    };
    recover_locked(&mut cx)?;
    let mut runs = store.runs()?;
    if let Some(waiting) = runs.iter().find(|r| r.state == RunState::PendingReboot) {
        return Err(ApplyError::PendingReboot {
            run: waiting.id.clone(),
        });
    }
    if scan.catalog_version != catalog.version {
        return Err(ApplyError::StaleScan {
            scan: scan.catalog_version,
            catalog: catalog.version,
        });
    }
    let plans = planner::build_plans(scan, catalog, &store.preferences()?);
    let plan = planner::select(&plans, catalog, kind, excluded)?;
    let order = ordered(&plan, catalog);

    let started = OffsetDateTime::now_utc();
    let mut id = new_run_id(started);
    while runs.iter().any(|r| r.id == id) {
        id = format!("{:016x}", u64::from_str_radix(&id, 16).unwrap_or(0) + 1);
    }
    let mut run = Run {
        id,
        schema: RUN_SCHEMA,
        plan: kind,
        scan_id: scan.scan_id.clone(),
        catalog_version: catalog.version,
        started_at: started,
        finished_at: None,
        state: RunState::Applying,
        restore_point: None,
        items: order
            .iter()
            .map(|(_, tweak)| RunItem {
                tweak: tweak.id.clone(),
                phase: phase_of(tweak),
                status: ItemStatus::Pending,
                snapshot: None,
                error: None,
            })
            .collect(),
        measurements: Default::default(),
        undo: Vec::new(),
        confirmed_at: None,
        reopen: None,
    };
    store.save_run(&run)?;
    on_update(ApplyUpdate::Started(&run));
    if !run.items.is_empty() {
        let description = match kind {
            PlanKind::Optimized => "OSSI Optimizer - Optimized",
            PlanKind::AllIn => "OSSI Optimizer - All in",
        };
        if let Some(points) = cx.points.as_deref_mut() {
            run.restore_point = Some(points.begin(description));
        }
        store.save_run(&run)?;
    }

    let mut owners = ownership(&runs);
    let total = run.items.len() as u32;
    let mut stopped = false;
    for (index, (item, tweak)) in order.iter().enumerate() {
        if stopped || cancel.is_cancelled() {
            run.items[index].status = ItemStatus::Cancelled;
        } else if let Some(q) = tweak.requires.iter().find(|q| {
            run.items.iter().any(|i| {
                &i.tweak == *q
                    && !(i.status.owns() || i.status == ItemStatus::Skipped(SkipCause::AlreadySet))
            })
        }) {
            run.items[index].status = ItemStatus::Skipped(SkipCause::RequiresFailed(q.clone()));
        } else {
            on_update(ApplyUpdate::Progress(&ApplyProgress {
                run: run.id.clone(),
                tweak: tweak.id.clone(),
                index: index as u32 + 1,
                total,
                status: ItemStatus::Writing,
            }));
            stopped = !apply_one(
                &mut cx,
                &mut runs,
                &mut owners,
                &mut run,
                index,
                item,
                tweak,
            )?;
        }
        store.save_run(&run)?;
        on_update(ApplyUpdate::Progress(&ApplyProgress {
            run: run.id.clone(),
            tweak: tweak.id.clone(),
            index: index as u32 + 1,
            total,
            status: run.items[index].status.clone(),
        }));
    }

    if let (Some(points), Some(point)) = (cx.points.as_deref_mut(), &run.restore_point) {
        points.end(point);
    }
    run.state = if run
        .items
        .iter()
        .any(|i| i.status == ItemStatus::PendingReboot)
    {
        RunState::PendingReboot
    } else {
        RunState::Completed
    };
    run.finished_at = Some(OffsetDateTime::now_utc());
    store.save_run(&run)?;
    Ok(run)
}

/// Cleanup after an interruption (05 §7.4), before anything else happens.
/// Returns the runs it closed.
pub fn recover(
    store: &Store,
    catalog: &Catalog,
    sys: &mut impl OpSystem,
    points: &mut impl RestorePoints,
) -> Result<Vec<String>, ApplyError> {
    sys.ensure_writable()?;
    let _lock = store.lock()?;
    recover_locked(&mut Context {
        store,
        catalog,
        sys,
        points: Some(points),
    })
}

pub(crate) fn recover_locked<S: OpSystem, P: RestorePoints>(
    cx: &mut Context<'_, S, P>,
) -> Result<Vec<String>, ApplyError> {
    let mut closed = Vec::new();
    for mut run in cx.store.runs()? {
        if run.state != RunState::Applying {
            continue;
        }
        log::warn!("apply: run {} was interrupted; cleaning up", run.id);
        for item in &mut run.items {
            match item.status {
                ItemStatus::Pending => item.status = ItemStatus::Cancelled,
                ItemStatus::Writing => {
                    let Some(tweak) = cx.catalog.get(&item.tweak) else {
                        item.status = ItemStatus::FailedNotRestored;
                        item.error = Some(
                            OpFailure::new(
                                FailReason::CatalogChanged,
                                0,
                                "the tweak is not in the catalogue",
                            )
                            .at(0, OpPhase::Restore),
                        );
                        continue;
                    };
                    let ops = item
                        .snapshot
                        .as_ref()
                        .map(|s| s.ops.clone())
                        .unwrap_or_default();
                    let ops = match checked(tweak, &ops) {
                        Ok(ops) => ops,
                        Err(error) => {
                            log_error(&tweak.id, &error);
                            item.status = ItemStatus::FailedNotRestored;
                            item.error = Some(error);
                            continue;
                        }
                    };
                    match verify(cx.sys, tweak, ops) {
                        Ok(in_progress) => item.status = status_after(tweak, in_progress),
                        Err(_) => match rollback(cx.sys, tweak, ops) {
                            Ok(()) => {
                                item.status = ItemStatus::Failed;
                                item.error = Some(
                                    OpFailure::new(
                                        FailReason::Interrupted,
                                        0,
                                        "the app stopped in the middle of this tweak",
                                    )
                                    .at(0, OpPhase::Write),
                                );
                            }
                            Err(error) => {
                                log_error(&tweak.id, &error);
                                item.status = ItemStatus::FailedNotRestored;
                                item.error = Some(error);
                            }
                        },
                    }
                }
                _ => {}
            }
        }
        if let (Some(points), Some(point)) = (cx.points.as_deref_mut(), &run.restore_point) {
            points.end(point);
        }
        run.state = RunState::Interrupted;
        run.finished_at = Some(OffsetDateTime::now_utc());
        cx.store.save_run(&run)?;
        closed.push(run.id.clone());
    }
    Ok(closed)
}

/// What `apply` would do now (05 §14): every step but writing. Writes
/// nothing, creates no run and needs no elevation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DryRun {
    pub plan: PlanKind,
    pub warnings: Vec<Warning>,
    pub items: Vec<DryItem>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DryItem {
    pub tweak: String,
    pub phase: u8,
    pub outcome: DryOutcome,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum DryOutcome {
    Write(Vec<DryChange>),
    AlreadySet,
    Unknown(UnknownReason),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct DryChange {
    pub target: Target,
    pub current: OpValue,
    pub write: OpValue,
    /// The earlier run whose ownership would close (05 §5.2).
    pub owned_by: Option<String>,
}

pub fn dry_run(
    store: Option<&Store>,
    catalog: &Catalog,
    reader: &mut impl OpReader,
    scan: &ScanResult,
    kind: PlanKind,
    excluded: &[String],
) -> Result<DryRun, ApplyError> {
    if scan.catalog_version != catalog.version {
        return Err(ApplyError::StaleScan {
            scan: scan.catalog_version,
            catalog: catalog.version,
        });
    }
    let (runs, prefs) = match store {
        Some(store) => (store.runs()?, store.preferences()?),
        None => Default::default(),
    };
    let owners = ownership(&runs);
    let plans = planner::build_plans(scan, catalog, &prefs);
    let plan = planner::select(&plans, catalog, kind, excluded)?;
    let items = ordered(&plan, catalog)
        .into_iter()
        .map(|(item, tweak)| {
            let outcome = match read_all(reader, tweak) {
                Err(reason) => DryOutcome::Unknown(reason),
                Ok(reads) => {
                    let changes: Vec<DryChange> = to_write(tweak, item, &reads)
                        .into_iter()
                        .map(|(index, read)| DryChange {
                            target: read.target.clone(),
                            current: read.current.clone(),
                            write: tweak.ops[index].desired(),
                            owned_by: owners
                                .get(&read.target.place_key())
                                .map(|o| runs[o.run].id.clone()),
                        })
                        .collect();
                    if changes.is_empty() {
                        DryOutcome::AlreadySet
                    } else {
                        DryOutcome::Write(changes)
                    }
                }
            };
            DryItem {
                tweak: tweak.id.clone(),
                phase: phase_of(tweak),
                outcome,
            }
        })
        .collect();
    Ok(DryRun {
        plan: kind,
        warnings: warnings(&scan.profile),
        items,
    })
}

/// Saves a measurement in its run: before is taken right after the scan
/// (06 §4.1), after once the run is done or confirmed after the restart
/// (06 §4.2, §4.3).
pub fn record_measurement(
    store: &Store,
    run_id: &str,
    measurement: Measurement,
) -> Result<Run, ApplyError> {
    let _lock = store.lock()?;
    let mut run = store.run(run_id)?.ok_or_else(|| ApplyError::UnknownRun {
        id: run_id.to_owned(),
    })?;
    match measurement.phase {
        Phase::Before => run.measurements.before = Some(measurement),
        Phase::After => run.measurements.after = Some(measurement),
    }
    store.save_run(&run)?;
    Ok(run)
}

/// Every run, newest first.
pub fn history(store: &Store) -> Result<Vec<RunSummary>, ApplyError> {
    let mut runs: Vec<RunSummary> = store.runs()?.iter().map(Run::summary).collect();
    runs.reverse();
    Ok(runs)
}

/// What the app still owns in one run (05 §10): the tweaks undo can
/// restore, and the ones it owns but cannot undo.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Owned {
    pub undoable: Vec<String>,
    pub irreversible: Vec<String>,
}

/// By run id; a run that owns nothing has no entry.
pub fn owned(runs: &[Run], catalog: &Catalog) -> BTreeMap<String, Owned> {
    let owners = ownership(runs);
    let mut all = BTreeMap::new();
    for (r, run) in runs.iter().enumerate() {
        let mut owned = Owned::default();
        for (i, ops) in owned_by_item(&owners, r) {
            let Some(item) = run.items.get(i) else {
                continue;
            };
            let undoable = match (catalog.get(&item.tweak), &item.snapshot) {
                (Some(tweak), Some(snapshot)) => ops.iter().all(|&o| {
                    snapshot
                        .ops
                        .get(o)
                        .and_then(|snap| tweak.ops.get(snap.op))
                        .is_some_and(|op| !op.is_irreversible())
                }),
                _ => false,
            };
            if undoable {
                owned.undoable.push(item.tweak.clone());
            } else {
                owned.irreversible.push(item.tweak.clone());
            }
        }
        if !(owned.undoable.is_empty() && owned.irreversible.is_empty()) {
            all.insert(run.id.clone(), owned);
        }
    }
    all
}

/// A run for the report screen (07 §5.7).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct RunReport {
    pub run: Run,
    /// When both measurements exist (06 §8).
    pub comparisons: Option<Vec<crate::measure::Comparison>>,
    pub owned: Owned,
}

pub fn report(store: &Store, catalog: &Catalog, id: &str) -> Result<Option<RunReport>, ApplyError> {
    let runs = store.runs()?;
    let mut owned = owned(&runs, catalog);
    Ok(runs.into_iter().find(|run| run.id == id).map(|run| {
        let comparisons = match (&run.measurements.before, &run.measurements.after) {
            (Some(before), Some(after)) => Some(crate::measure::compare(before, after)),
            _ => None,
        };
        RunReport {
            owned: owned.remove(&run.id).unwrap_or_default(),
            comparisons,
            run,
        }
    }))
}

/// Every run, newest first, and what each still owns (07 §5.8).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct History {
    pub runs: Vec<RunSummary>,
    pub owned: BTreeMap<String, Owned>,
}

pub fn overview(store: &Store, catalog: &Catalog) -> Result<History, ApplyError> {
    let runs = store.runs()?;
    let owned = owned(&runs, catalog);
    let mut summaries: Vec<RunSummary> = runs.iter().map(Run::summary).collect();
    summaries.reverse();
    Ok(History {
        runs: summaries,
        owned,
    })
}

/// How a run gets its after measurement (06 §4.2, §4.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum After {
    /// Nothing to do: no usable before measurement, the run still waits,
    /// or after is taken.
    Nothing,
    /// Taken, but Windows had not yet written the boot after the restart.
    RefreshBoot { since: Option<OffsetDateTime> },
    /// Wait, then measure. After a restart, boot times are those of the
    /// first boot since the run finished.
    Measure {
        settle: crate::measure::Settle,
        since: Option<OffsetDateTime>,
    },
}

pub fn after(run: &Run) -> After {
    let compared = run
        .measurements
        .before
        .as_ref()
        .is_some_and(|before| before.status != crate::measure::MeasureStatus::Skipped);
    let waiting =
        run.state != RunState::Completed || run.items.iter().any(|i| i.status.is_pending());
    // Once something is undone, an after measurement no longer shows the run.
    let undone = run.undo.iter().any(|r| {
        matches!(
            r.status,
            UndoStatus::Restored | UndoStatus::RestoredPendingReboot
        )
    });
    if !compared || waiting || undone {
        return After::Nothing;
    }
    let restarted = run.confirmed_at.is_some();
    let since = run.finished_at.filter(|_| restarted);
    match &run.measurements.after {
        Some(after) if crate::measure::boot_missing(after) && restarted => {
            After::RefreshBoot { since }
        }
        Some(_) => After::Nothing,
        None if restarted => After::Measure {
            settle: crate::measure::Settle::Uptime,
            since,
        },
        None => After::Measure {
            settle: crate::measure::Settle::Seconds(10),
            since: None,
        },
    }
}

/// Takes the after measurement `after` asks for and saves it in the run
/// (06 §4.2, §4.3), with progress once a second. Skipping (`cancel`) saves a
/// skipped measurement, so the report shows `—` and does not ask again.
pub fn measure_after(
    store: &Store,
    run_id: &str,
    cancel: &Cancel,
    mut on_progress: impl FnMut(crate::measure::MeasureProgress),
) -> Result<(), ApplyError> {
    let run = store.run(run_id)?.ok_or_else(|| ApplyError::UnknownRun {
        id: run_id.to_owned(),
    })?;
    let measurement = match after(&run) {
        After::Nothing => return Ok(()),
        After::RefreshBoot { since } => {
            let Some(mut after) = run.measurements.after else {
                return Ok(());
            };
            crate::measure::refresh_boot(&mut after, since);
            after
        }
        After::Measure { settle, since } => {
            crate::measure::settle(settle, cancel, &mut on_progress)
                .and_then(|()| {
                    crate::measure::measure(Phase::After, since, cancel, &mut on_progress)
                })
                .unwrap_or_else(|crate::measure::MeasureError::Cancelled| {
                    log::info!("measure: the after measurement of {run_id} was skipped");
                    Measurement::skipped(Phase::After, OffsetDateTime::now_utc())
                })
        }
    };
    record_measurement(store, run_id, measurement)?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;

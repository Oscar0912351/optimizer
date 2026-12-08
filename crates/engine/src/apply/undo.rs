//! Undo (05 §10): one tweak, one run or everything the app owns. Only what
//! the app owns is touched, and only when it still stands as written.

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::{
    checked, log_error, ownership, recover_locked, rollback, ApplyError, Context, OpFailure,
    OpSystem, Owner, RestorePoints,
};
use crate::catalog::{Catalog, OpRead, Reboot};
use crate::run::{
    FailReason, ItemStatus, OpPhase, OpSnapshot, Run, RunItem, RunState, UndoRecord, UndoStatus,
};
use crate::store::Store;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct UndoReport {
    pub items: Vec<UndoItem>,
    /// The strongest need among what was restored (05 §10.2).
    pub reboot: Reboot,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct UndoItem {
    pub run: String,
    pub tweak: String,
    pub status: UndoStatus,
    pub error: Option<crate::run::OpError>,
}

/// No restore points while undoing; recovery only closes interrupted runs.
pub(crate) struct NoPoints;

impl RestorePoints for NoPoints {
    fn begin(&mut self, _description: &str) -> crate::run::RestorePoint {
        crate::run::RestorePoint {
            outcome: crate::run::RestoreOutcome::Failed,
            sequence: None,
            created_at: None,
            code: None,
            duration_ms: None,
        }
    }

    fn end(&mut self, _point: &crate::run::RestorePoint) {}
}

/// Undoes one tweak (05 §10.2). `owned` are the snapshot operations the app
/// still owns.
fn undo_item(
    sys: &mut impl OpSystem,
    catalog: &Catalog,
    item: &RunItem,
    owned: &[usize],
    force: bool,
) -> UndoRecord {
    let record = |status, released: Vec<usize>, error| UndoRecord {
        at: OffsetDateTime::now_utc(),
        tweak: item.tweak.clone(),
        status,
        released,
        error,
    };
    let failed = |error: crate::run::OpError| {
        log_error(&item.tweak, &error);
        record(UndoStatus::Failed, Vec::new(), Some(error))
    };
    let Some(tweak) = catalog.get(&item.tweak) else {
        return failed(
            OpFailure::new(
                FailReason::CatalogChanged,
                0,
                "the tweak is not in the catalogue",
            )
            .at(0, OpPhase::Restore),
        );
    };
    let Some(snapshot) = &item.snapshot else {
        return record(UndoStatus::NotRestorable, Vec::new(), None);
    };
    let ops: Vec<OpSnapshot> = owned
        .iter()
        .filter_map(|&o| snapshot.ops.get(o).cloned())
        .collect();
    let ops = match checked(tweak, &ops) {
        Ok(ops) => ops,
        Err(error) => return failed(error),
    };
    if ops.iter().any(|snap| tweak.ops[snap.op].is_irreversible()) {
        return record(UndoStatus::NotRestorable, Vec::new(), None);
    }

    let mut reads: BTreeMap<usize, Vec<OpRead>> = BTreeMap::new();
    let mut drifted = false;
    for snap in ops {
        let op = &tweak.ops[snap.op];
        if let Entry::Vacant(slot) = reads.entry(snap.op) {
            match sys.read(op) {
                Ok(read) => {
                    slot.insert(read);
                }
                Err(reason) => {
                    return failed(
                        OpFailure::new(FailReason::Unreadable, 0, reason.to_string())
                            .at(snap.op, OpPhase::Restore),
                    )
                }
            }
        }
        let key = snap.target.place_key();
        match reads
            .get(&snap.op)
            .and_then(|r| r.iter().find(|read| read.target.place_key() == key))
        {
            Some(read) => drifted |= read.current != snap.written,
            None => {
                return failed(
                    OpFailure::new(FailReason::NotFound, 0, "the place no longer exists")
                        .at(snap.op, OpPhase::Restore),
                )
            }
        }
    }
    if drifted && !force {
        log::info!(
            "undo: {} was changed by something else since; not touched",
            item.tweak
        );
        return record(UndoStatus::Drifted, Vec::new(), None);
    }
    match rollback(sys, tweak, ops) {
        Ok(()) => record(
            if tweak.reboot == Reboot::None {
                UndoStatus::Restored
            } else {
                UndoStatus::RestoredPendingReboot
            },
            owned.to_vec(),
            None,
        ),
        Err(error) => failed(error),
    }
}

/// The owned snapshot operations of one item, by item.
pub(crate) fn owned_by_item(
    owners: &BTreeMap<String, Owner>,
    run: usize,
) -> BTreeMap<usize, Vec<usize>> {
    let mut items: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for owner in owners.values().filter(|o| o.run == run) {
        items.entry(owner.item).or_default().push(owner.op);
    }
    for ops in items.values_mut() {
        ops.sort_unstable();
    }
    items
}

/// A run waiting for a restart is done with when nothing it left pending is
/// owned any more (05 §3).
fn settle(run: &mut Run, owners_left: &BTreeMap<usize, Vec<usize>>) {
    if run.state == RunState::PendingReboot
        && !run.items.iter().enumerate().any(|(i, item)| {
            item.status == ItemStatus::PendingReboot && owners_left.contains_key(&i)
        })
    {
        run.state = RunState::Completed;
    }
}

struct Undoer<'a, S> {
    store: &'a Store,
    catalog: &'a Catalog,
    sys: &'a mut S,
    runs: Vec<Run>,
    report: UndoReport,
}

impl<S: OpSystem> Undoer<'_, S> {
    /// Undoes the given items of one run, newest first.
    fn run(&mut self, r: usize, only: Option<&[String]>, force: bool) -> Result<(), ApplyError> {
        let owners = ownership(&self.runs);
        let owned = owned_by_item(&owners, r);
        for (&i, ops) in owned.iter().rev() {
            let item = self.runs[r].items[i].clone();
            if only.is_some_and(|only| !only.contains(&item.tweak)) {
                continue;
            }
            let record = undo_item(self.sys, self.catalog, &item, ops, force);
            if matches!(
                record.status,
                UndoStatus::Restored | UndoStatus::RestoredPendingReboot
            ) {
                if let Some(tweak) = self.catalog.get(&item.tweak) {
                    self.report.reboot = self.report.reboot.max(tweak.reboot);
                }
            }
            self.report.items.push(super::undo::UndoItem {
                run: self.runs[r].id.clone(),
                tweak: item.tweak.clone(),
                status: record.status,
                error: record.error.clone(),
            });
            self.runs[r].undo.push(record);
            self.store.save_run(&self.runs[r])?;
        }
        let left = owned_by_item(&ownership(&self.runs), r);
        settle(&mut self.runs[r], &left);
        self.store.save_run(&self.runs[r])?;
        Ok(())
    }
}

fn begin<'a, S: OpSystem>(
    store: &'a Store,
    catalog: &'a Catalog,
    sys: &'a mut S,
) -> Result<Undoer<'a, S>, ApplyError> {
    recover_locked(&mut Context {
        store,
        catalog,
        sys: &mut *sys,
        points: None::<&mut NoPoints>,
    })?;
    Ok(Undoer {
        store,
        catalog,
        runs: store.runs()?,
        sys,
        report: UndoReport {
            items: Vec::new(),
            reboot: Reboot::None,
        },
    })
}

/// Undoes one run, or only some of its tweaks (01 §6). `force` is "Restore
/// original anyway" and applies to exactly one tweak (05 §10.2). Undoing a
/// single tweak also deselects it from then on (B33).
pub fn undo(
    store: &Store,
    catalog: &Catalog,
    sys: &mut impl OpSystem,
    run_id: &str,
    only: Option<&[String]>,
    force: bool,
) -> Result<UndoReport, ApplyError> {
    if force && only.is_none_or(|o| o.len() != 1) {
        return Err(ApplyError::ForceNeedsOneTweak);
    }
    sys.ensure_writable()?;
    let _lock = store.lock()?;
    let mut undoer = begin(store, catalog, sys)?;
    let r = undoer
        .runs
        .iter()
        .position(|run| run.id == run_id)
        .ok_or_else(|| ApplyError::UnknownRun {
            id: run_id.to_owned(),
        })?;
    if let Some(id) = only
        .unwrap_or_default()
        .iter()
        .find(|id| !undoer.runs[r].items.iter().any(|i| &i.tweak == *id))
    {
        return Err(ApplyError::NotInRun {
            run: run_id.to_owned(),
            id: id.clone(),
        });
    }
    undoer.run(r, only, force)?;
    let report = undoer.report;
    if let Some([single]) = only {
        let restored = report.items.iter().any(|i| {
            &i.tweak == single
                && matches!(
                    i.status,
                    UndoStatus::Restored | UndoStatus::RestoredPendingReboot
                )
        });
        if restored {
            let mut prefs = store.preferences()?;
            if prefs.excluded.insert(single.clone()) {
                store.save_preferences(&prefs)?;
            }
        }
    }
    Ok(report)
}

/// Undoes everything the app owns, newest run first (05 §10.1). Leaves
/// deselections alone.
pub fn undo_all(
    store: &Store,
    catalog: &Catalog,
    sys: &mut impl OpSystem,
) -> Result<UndoReport, ApplyError> {
    sys.ensure_writable()?;
    let _lock = store.lock()?;
    let mut undoer = begin(store, catalog, sys)?;
    for r in (0..undoer.runs.len()).rev() {
        undoer.run(r, None, false)?;
    }
    Ok(undoer.report)
}

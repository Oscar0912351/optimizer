//! The planner (04): scan + catalogue + deselections → Optimized and All
//! in. Pure computation: it reads and writes nothing on the machine, and the
//! same input gives the same plans byte for byte.

mod checklist;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub use checklist::{findings, Finding};

use crate::catalog::{
    BlockReason, Catalog, Context, Cost, Effect, Evidence, Group, Lifecycle, OpValue, Reboot,
    Target, Tier, Truth, Tweak,
};
use crate::profile::UnknownReason;
use crate::scan::ScanResult;
use crate::state::{TweakState, TweakStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum PlanKind {
    Optimized,
    AllIn,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Plans {
    pub scan_id: String,
    pub catalog_version: u32,
    pub optimized: Plan,
    pub all_in: Plan,
    /// All in changes nothing beyond Optimized; the UI says so instead of
    /// showing two different plans (04 §11).
    pub all_in_adds_nothing: bool,
    /// Manual findings (02 §5); not part of either plan.
    pub checklist: Vec<Finding>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Plan {
    pub kind: PlanKind,
    pub items: Vec<PlanItem>,
    pub skipped: Vec<Skipped>,
    pub summary: PlanSummary,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct PlanItem {
    pub tweak: String,
    pub group: Group,
    pub selected: bool,
    pub costs: Vec<Cost>,
    pub reboot: Reboot,
    pub effect: Effect,
    pub evidence: Evidence,
    /// Not locked yet; only in development builds (09 fase 3).
    pub candidate: bool,
    /// Only what is not already as wanted (04 §4).
    pub changes: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Change {
    pub target: Target,
    pub current: OpValue,
    pub desired: OpValue,
    /// Set when the change can be deselected on its own, as each startup
    /// app can (04 §9): `<tweak>/<entry>`.
    pub id: Option<String>,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Skipped {
    pub tweak: String,
    pub reason: SkipReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    AlreadySet,
    NotApplicable,
    Unknown(UnknownReason),
    Replaced(String),
    RequiresMissing(String),
    Blocked(BlockReason),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct PlanSummary {
    /// Selected tweaks.
    pub count: u32,
    /// Selected changes, startup apps counted one by one.
    pub changes: u32,
    pub per_cost: BTreeMap<Cost, u32>,
    pub reboot: Reboot,
    /// Always shown by name before confirming (04 §8).
    pub irreversible: Vec<String>,
}

/// Deselections kept for the next run (B27, B33), the same for guest and
/// account. Tweak ids, or `<tweak>/<entry>` for one startup app.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    #[serde(default)]
    pub excluded: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum PlanError {
    /// The UI can only deselect what is in the plan (04 §7).
    #[error("`{id}` is not in the plan")]
    NotInPlan { id: String },
}

enum Outcome {
    Item(Vec<Change>),
    Skip(SkipReason),
}

fn in_plan(tweak: &Tweak, kind: PlanKind) -> bool {
    tweak.tier == Tier::Optimized || kind == PlanKind::AllIn
}

fn changes(tweak: &Tweak, status: &TweakStatus) -> Vec<Change> {
    status
        .ops
        .iter()
        .filter(|op| !op.matches)
        .map(|op| Change {
            id: match &op.target {
                Target::StartupEntry(entry) => Some(format!("{}/{}", tweak.id, entry.id)),
                _ => None,
            },
            target: op.target.clone(),
            current: op.current.clone(),
            desired: op.desired.clone(),
            selected: true,
        })
        .collect()
}

/// Steps 2 and 3 of 04 §4 for one tweak.
fn first_steps(tweak: &Tweak, status: Option<&TweakStatus>, context: &Context) -> Outcome {
    let Some(status) = status else {
        return Outcome::Skip(SkipReason::Unknown(UnknownReason::Failed(
            "the scan has no state for this tweak".into(),
        )));
    };
    match &status.state {
        TweakState::Applied => return Outcome::Skip(SkipReason::AlreadySet),
        TweakState::NotApplicable => return Outcome::Skip(SkipReason::NotApplicable),
        TweakState::Unknown(reason) => return Outcome::Skip(SkipReason::Unknown(reason.clone())),
        TweakState::NotApplied | TweakState::Partial => {}
    }
    if let Some(blocked) = &tweak.blocked_when {
        match blocked.when.eval(context) {
            Truth::True => return Outcome::Skip(SkipReason::Blocked(blocked.reason)),
            Truth::Unknown(reason) => return Outcome::Skip(SkipReason::Unknown(reason)),
            Truth::False => {}
        }
    }
    Outcome::Item(changes(tweak, status))
}

fn build_plan(
    kind: PlanKind,
    scan: &ScanResult,
    catalog: &Catalog,
    context: &Context,
    excluded: &BTreeSet<String>,
) -> Plan {
    let tweaks: Vec<&Tweak> = catalog.plannable().filter(|t| in_plan(t, kind)).collect();
    let state_of = |id: &str| scan.states.iter().find(|s| s.tweak == id);
    let mut outcomes: Vec<Outcome> = tweaks
        .iter()
        .map(|t| first_steps(t, state_of(&t.id), context))
        .collect();

    // Step 4: a candidate replaced by another candidate leaves this plan. A
    // tweak that is itself replaced does not replace others.
    let candidates: BTreeSet<&str> = tweaks
        .iter()
        .zip(&outcomes)
        .filter(|(_, o)| matches!(o, Outcome::Item(_)))
        .map(|(t, _)| t.id.as_str())
        .collect();
    let replaced_by = |id: &str| {
        tweaks
            .iter()
            .find(|r| candidates.contains(r.id.as_str()) && r.replaces.iter().any(|x| x == id))
            .map(|r| r.id.clone())
    };
    let replacements: Vec<Option<String>> = tweaks
        .iter()
        .zip(&outcomes)
        .map(|(t, o)| match o {
            Outcome::Item(_) => replaced_by(&t.id).filter(|r| replaced_by(r).is_none()),
            Outcome::Skip(_) => None,
        })
        .collect();
    for (outcome, replacement) in outcomes.iter_mut().zip(replacements) {
        if let Some(by) = replacement {
            *outcome = Outcome::Skip(SkipReason::Replaced(by));
        }
    }

    // `requires`: the other tweak must be in the plan or already set.
    loop {
        let present: BTreeSet<&str> = tweaks
            .iter()
            .zip(&outcomes)
            .filter(|(t, o)| {
                matches!(o, Outcome::Item(_))
                    || state_of(&t.id).is_some_and(|s| s.state == TweakState::Applied)
            })
            .map(|(t, _)| t.id.as_str())
            .collect();
        let missing: Vec<(usize, String)> = tweaks
            .iter()
            .zip(&outcomes)
            .enumerate()
            .filter(|(_, (_, o))| matches!(o, Outcome::Item(_)))
            .filter_map(|(i, (t, _))| {
                t.requires
                    .iter()
                    .find(|q| {
                        !present.contains(q.as_str())
                            && !state_of(q).is_some_and(|s| s.state == TweakState::Applied)
                    })
                    .map(|q| (i, q.clone()))
            })
            .collect();
        if missing.is_empty() {
            break;
        }
        for (i, q) in missing {
            outcomes[i] = Outcome::Skip(SkipReason::RequiresMissing(q));
        }
    }

    let mut items = Vec::new();
    let mut skipped = Vec::new();
    for (tweak, outcome) in tweaks.iter().zip(outcomes) {
        match outcome {
            Outcome::Item(changes) => items.push(PlanItem {
                tweak: tweak.id.clone(),
                group: tweak.group,
                selected: true,
                costs: tweak.costs.clone(),
                reboot: tweak.reboot,
                effect: tweak.effect,
                evidence: tweak.evidence,
                candidate: tweak.lifecycle == Lifecycle::Candidate,
                changes,
            }),
            Outcome::Skip(reason) => skipped.push(Skipped {
                tweak: tweak.id.clone(),
                reason,
            }),
        }
    }
    let mut plan = Plan {
        kind,
        items,
        skipped,
        summary: PlanSummary::default(),
    };
    apply_selection(&mut plan, catalog, excluded);
    plan
}

/// Marks what is deselected, deselects tweaks whose required tweak is
/// deselected (04 §6), and sums up what stays selected.
fn apply_selection(plan: &mut Plan, catalog: &Catalog, excluded: &BTreeSet<String>) {
    for item in &mut plan.items {
        item.selected = !excluded.contains(&item.tweak);
        for change in &mut item.changes {
            change.selected = change.id.as_ref().is_none_or(|id| !excluded.contains(id));
        }
        let selectable = item.changes.iter().filter(|c| c.id.is_some()).count();
        if selectable > 0
            && item
                .changes
                .iter()
                .filter(|c| c.id.is_some() && c.selected)
                .count()
                == 0
        {
            item.selected = false;
        }
    }
    loop {
        let deselected: BTreeSet<String> = plan
            .items
            .iter()
            .filter(|i| !i.selected)
            .map(|i| i.tweak.clone())
            .collect();
        let mut changed = false;
        for item in plan.items.iter_mut().filter(|i| i.selected) {
            let requires = catalog.get(&item.tweak).map(|t| &t.requires);
            if requires.is_some_and(|r| r.iter().any(|q| deselected.contains(q))) {
                item.selected = false;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut summary = PlanSummary::default();
    for item in plan.items.iter().filter(|i| i.selected) {
        summary.count += 1;
        summary.changes += item.changes.iter().filter(|c| c.selected).count() as u32;
        for cost in &item.costs {
            *summary.per_cost.entry(*cost).or_default() += 1;
        }
        summary.reboot = summary.reboot.max(item.reboot);
        if item.costs.contains(&Cost::Irreversible) {
            summary.irreversible.push(item.tweak.clone());
        }
    }
    plan.summary = summary;
}

/// Both plans for a scan (04 §3).
pub fn build_plans(scan: &ScanResult, catalog: &Catalog, prefs: &Preferences) -> Plans {
    let context = Context::new(&scan.profile);
    let optimized = build_plan(
        PlanKind::Optimized,
        scan,
        catalog,
        &context,
        &prefs.excluded,
    );
    let all_in = build_plan(PlanKind::AllIn, scan, catalog, &context, &prefs.excluded);
    let ids =
        |plan: &Plan| -> BTreeSet<String> { plan.items.iter().map(|i| i.tweak.clone()).collect() };
    Plans {
        scan_id: scan.scan_id.clone(),
        catalog_version: catalog.version,
        all_in_adds_nothing: ids(&optimized) == ids(&all_in),
        optimized,
        all_in,
        checklist: findings(&scan.profile),
    }
}

/// The plan `apply` would run: the chosen plan with exactly the given
/// deselections, only what stays selected. Rejects ids that are not in the
/// plan (04 §7).
pub fn select(
    plans: &Plans,
    catalog: &Catalog,
    kind: PlanKind,
    excluded: &[String],
) -> Result<Plan, PlanError> {
    let mut plan = match kind {
        PlanKind::Optimized => plans.optimized.clone(),
        PlanKind::AllIn => plans.all_in.clone(),
    };
    let known: BTreeSet<&str> = plan
        .items
        .iter()
        .flat_map(|i| {
            std::iter::once(i.tweak.as_str())
                .chain(i.changes.iter().filter_map(|c| c.id.as_deref()))
        })
        .collect();
    if let Some(id) = excluded.iter().find(|id| !known.contains(id.as_str())) {
        return Err(PlanError::NotInPlan { id: id.clone() });
    }
    apply_selection(&mut plan, catalog, &excluded.iter().cloned().collect());
    plan.items.retain(|i| i.selected);
    for item in &mut plan.items {
        item.changes.retain(|c| c.selected);
    }
    Ok(plan)
}

#[cfg(test)]
mod tests;

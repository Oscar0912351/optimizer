//! Before and after, and whether a difference is a difference (06 §6). The
//! engine decides; the UI only shows the verdict.

use serde::{Deserialize, Serialize};

use super::{BootKind, MeasureStatus, Measurement, MetricId, MetricValue, SETTLED_UPTIME_S};
use crate::profile::{Probe, UnknownReason};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Better,
    Worse,
    NoDifference,
    Unavailable,
}

/// Why a comparison has no verdict although both values may be known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Note {
    /// One of the measurements was skipped.
    Skipped,
    /// One of the measurements had fewer than 20 samples without input.
    Disturbed,
    /// One was taken on battery and the other on mains power.
    DifferentPowerSource,
    /// One was taken less than 5 minutes after Windows started.
    ShortlyAfterStart,
    /// The power source or the time since start of one is unknown.
    ConditionsUnknown,
    /// Before and after are the same boot; there was no restart.
    SameBoot,
    /// One of the boots was not a full boot, or its type is unknown.
    NotFullBoot,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Comparison {
    pub id: MetricId,
    pub before: Probe<f64>,
    pub after: Probe<f64>,
    /// `after - before` when both are known.
    pub change: Option<f64>,
    pub verdict: Verdict,
    pub note: Option<Note>,
}

/// The smallest change that counts, in the metric's unit (06 §6). Set by the
/// A/A test on the test machine so that no pair without changes gets a
/// verdict; boot times are not calibrated yet (06 §10).
pub fn threshold(id: MetricId) -> f64 {
    match id {
        MetricId::CpuIdle => 11.5,
        MetricId::Dpc | MetricId::Interrupt => 0.1,
        MetricId::MemUsed => 1050.0,
        MetricId::Processes => 15.0,
        MetricId::Services => 2.0,
        MetricId::BootTotal | MetricId::BootMain | MetricId::BootPost => 3.0,
    }
}

fn value(measurement: &Measurement, id: MetricId) -> Probe<MetricValue> {
    measurement
        .metrics
        .iter()
        .find(|metric| metric.id == id)
        .map_or(Probe::Unknown(UnknownReason::NotRecorded), |metric| {
            metric.value.clone()
        })
}

fn boot_note(before: &Measurement, after: &Measurement) -> Option<Note> {
    let (Probe::Known(b), Probe::Known(a)) = (&before.boot, &after.boot) else {
        return None;
    };
    if b.started_at == a.started_at {
        return Some(Note::SameBoot);
    }
    let full = |kind: &Probe<BootKind>| *kind == Probe::Known(BootKind::Full);
    (!full(&b.kind) || !full(&a.kind)).then_some(Note::NotFullBoot)
}

fn idle_note(before: &Measurement, after: &Measurement) -> Option<Note> {
    let both = [before, after];
    if both.iter().any(|m| m.status == MeasureStatus::Disturbed) {
        return Some(Note::Disturbed);
    }
    let (Probe::Known(b), Probe::Known(a)) = (
        &before.conditions.power_source,
        &after.conditions.power_source,
    ) else {
        return Some(Note::ConditionsUnknown);
    };
    if b != a {
        return Some(Note::DifferentPowerSource);
    }
    let mut uptimes = both.iter().map(|m| m.conditions.uptime_s.known().copied());
    if uptimes.clone().any(|uptime| uptime.is_none()) {
        return Some(Note::ConditionsUnknown);
    }
    uptimes
        .any(|uptime| uptime.is_some_and(|s| s < SETTLED_UPTIME_S))
        .then_some(Note::ShortlyAfterStart)
}

fn verdict(id: MetricId, before: &MetricValue, after: &MetricValue) -> Verdict {
    let change = after.median - before.median;
    let spread = (before.p75 - before.p25).max(after.p75 - after.p25);
    if change.abs() <= threshold(id) || change.abs() <= spread {
        Verdict::NoDifference
    } else if change < 0.0 {
        // Every metric is better lower.
        Verdict::Better
    } else {
        Verdict::Worse
    }
}

/// One comparison per metric, in `MetricId::ALL` order.
pub fn compare(before: &Measurement, after: &Measurement) -> Vec<Comparison> {
    let skipped = [before, after]
        .iter()
        .any(|m| m.status == MeasureStatus::Skipped);
    MetricId::ALL
        .iter()
        .map(|&id| {
            let b = value(before, id);
            let a = value(after, id);
            let median = |v: &Probe<MetricValue>| match v {
                Probe::Known(v) => Probe::Known(v.median),
                Probe::Unknown(reason) => Probe::Unknown(reason.clone()),
            };
            let note = if skipped {
                Some(Note::Skipped)
            } else if id.is_boot() {
                boot_note(before, after)
            } else {
                idle_note(before, after)
            };
            let (change, verdict) = match (&b, &a) {
                (Probe::Known(bv), Probe::Known(av)) => (
                    Some(av.median - bv.median),
                    if note.is_some() {
                        Verdict::Unavailable
                    } else {
                        verdict(id, bv, av)
                    },
                ),
                _ => (None, Verdict::Unavailable),
            };
            Comparison {
                id,
                before: median(&b),
                after: median(&a),
                change,
                verdict,
                note,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use time::macros::datetime;

    use super::*;
    use crate::measure::{BootInfo, Conditions, Metric, Phase};
    use crate::profile::PowerSource;

    fn flat(value: f64) -> Probe<MetricValue> {
        Probe::Known(MetricValue {
            median: value,
            p25: value,
            p75: value,
        })
    }

    fn measurement(phase: Phase, cpu: Probe<MetricValue>) -> Measurement {
        Measurement {
            phase,
            started_at: datetime!(2026-12-05 18:00 UTC),
            conditions: Conditions {
                power_source: Probe::Known(PowerSource::Ac),
                uptime_s: Probe::Known(3_600),
                samples_total: 30,
                samples_discarded: 0,
            },
            status: MeasureStatus::Ok,
            metrics: vec![
                Metric {
                    id: MetricId::CpuIdle,
                    value: cpu,
                },
                Metric {
                    id: MetricId::BootTotal,
                    value: flat(30.0),
                },
            ],
            boot: Probe::Known(BootInfo {
                started_at: datetime!(2026-12-05 16:12 UTC),
                kind: Probe::Known(BootKind::Full),
            }),
        }
    }

    fn cpu(before: &Measurement, after: &Measurement) -> Comparison {
        compare(before, after)
            .into_iter()
            .find(|c| c.id == MetricId::CpuIdle)
            .unwrap()
    }

    #[test]
    fn a_change_above_threshold_and_spread_counts() {
        let before = measurement(Phase::Before, flat(20.0));
        let after = measurement(Phase::After, flat(2.0));
        let c = cpu(&before, &after);
        assert_eq!(c.verdict, Verdict::Better);
        assert_eq!(c.change, Some(-18.0));
        assert_eq!(cpu(&after, &before).verdict, Verdict::Worse);
    }

    #[test]
    fn a_change_within_threshold_is_no_difference() {
        let before = measurement(Phase::Before, flat(5.0));
        let after = measurement(Phase::After, flat(5.0 - threshold(MetricId::CpuIdle)));
        assert_eq!(cpu(&before, &after).verdict, Verdict::NoDifference);
    }

    #[test]
    fn a_change_within_the_spread_is_no_difference() {
        let before = measurement(
            Phase::Before,
            Probe::Known(MetricValue {
                median: 30.0,
                p25: 2.0,
                p75: 45.0,
            }),
        );
        let after = measurement(Phase::After, flat(3.0));
        assert_eq!(cpu(&before, &after).verdict, Verdict::NoDifference);
    }

    #[test]
    fn a_disturbed_measurement_shows_values_without_verdict() {
        let before = measurement(Phase::Before, flat(5.0));
        let mut after = measurement(Phase::After, flat(1.0));
        after.status = MeasureStatus::Disturbed;
        let c = cpu(&before, &after);
        assert_eq!(c.verdict, Verdict::Unavailable);
        assert_eq!(c.note, Some(Note::Disturbed));
        assert_eq!(c.after, Probe::Known(1.0));
    }

    #[test]
    fn different_conditions_give_no_verdict() {
        let before = measurement(Phase::Before, flat(5.0));
        let mut after = measurement(Phase::After, flat(1.0));
        after.conditions.power_source = Probe::Known(PowerSource::Battery);
        assert_eq!(cpu(&before, &after).note, Some(Note::DifferentPowerSource));
        let mut early = measurement(Phase::Before, flat(5.0));
        early.conditions.uptime_s = Probe::Known(120);
        assert_eq!(cpu(&early, &after).note, Some(Note::DifferentPowerSource));
        after.conditions.power_source = Probe::Known(PowerSource::Ac);
        assert_eq!(cpu(&early, &after).note, Some(Note::ShortlyAfterStart));
        early.conditions.uptime_s = Probe::Unknown(UnknownReason::NotRecorded);
        assert_eq!(cpu(&early, &after).note, Some(Note::ConditionsUnknown));
    }

    #[test]
    fn an_unknown_value_is_unavailable() {
        let before = measurement(Phase::Before, Probe::Unknown(UnknownReason::NeedsElevation));
        let after = measurement(Phase::After, flat(1.0));
        let c = cpu(&before, &after);
        assert_eq!(c.verdict, Verdict::Unavailable);
        assert_eq!(c.change, None);
        assert_eq!(c.note, None);
    }

    #[test]
    fn a_skipped_measurement_compares_nothing() {
        let before = Measurement::skipped(Phase::Before, datetime!(2026-12-05 18:00 UTC));
        let after = measurement(Phase::After, flat(1.0));
        for c in compare(&before, &after) {
            assert_eq!(c.verdict, Verdict::Unavailable);
            assert_eq!(c.note, Some(Note::Skipped));
            assert_eq!(c.before, Probe::Unknown(UnknownReason::Skipped));
        }
    }

    #[test]
    fn boot_times_need_two_different_full_boots() {
        let boot = |before: &Measurement, after: &Measurement| {
            compare(before, after)
                .into_iter()
                .find(|c| c.id == MetricId::BootTotal)
                .unwrap()
        };
        let before = measurement(Phase::Before, flat(5.0));
        let mut after = measurement(Phase::After, flat(5.0));
        after.metrics[1].value = flat(20.0);
        assert_eq!(boot(&before, &after).note, Some(Note::SameBoot));

        after.boot = Probe::Known(BootInfo {
            started_at: datetime!(2026-12-05 19:00 UTC),
            kind: Probe::Known(BootKind::Full),
        });
        assert_eq!(boot(&before, &after).verdict, Verdict::Better);

        after.boot = Probe::Known(BootInfo {
            started_at: datetime!(2026-12-05 19:00 UTC),
            kind: Probe::Known(BootKind::FastStartup),
        });
        let c = boot(&before, &after);
        assert_eq!(
            (c.verdict, c.note),
            (Verdict::Unavailable, Some(Note::NotFullBoot))
        );
    }
}

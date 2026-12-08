//! Boot time from the event log (06 §7) and the time since the last start.
//!
//! The times come from event 100 in Diagnostics-Performance (needs
//! elevation). Its boot type comes from Kernel-Boot event 27 of the same
//! boot in the System log, which can be read without elevation.

use serde::{Deserialize, Serialize};
use time::{Duration, OffsetDateTime};
use windows::Win32::System::SystemInformation::GetTickCount64;

use crate::profile::{probe_in, Probe, ProbeResult, UnknownReason};
use crate::sys::eventlog::{self, Direction, Value};
use crate::sys::services;

/// The Diagnostic Policy Service writes event 100.
const DIAGNOSTIC_POLICY: &str = "DPS";
const PERFORMANCE: &str = "Microsoft-Windows-Diagnostics-Performance/Operational";
const BOOT_EVENT: &str = "*[System[(EventID=100)]]";
const BOOT_PATHS: [&str; 5] = [
    "Event/EventData/Data[@Name='BootStartTime']",
    "Event/EventData/Data[@Name='BootEndTime']",
    "Event/EventData/Data[@Name='BootTime']",
    "Event/EventData/Data[@Name='MainPathBootTime']",
    "Event/EventData/Data[@Name='BootPostBootTime']",
];
const KERNEL_BOOT: &str =
    "*[System[Provider[@Name='Microsoft-Windows-Kernel-Boot'] and (EventID=27)]]";
const KERNEL_PATHS: [&str; 2] = [
    "Event/System/TimeCreated/@SystemTime",
    "Event/EventData/Data[@Name='BootType']",
];
/// Kernel-Boot 27 is written early in the boot it describes, 20 ms after
/// event 100's `BootStartTime` on the test machine (06 §10).
const KIND_SLACK: Duration = Duration::seconds(10);
/// Only the newest Kernel-Boot events are needed.
const KERNEL_EVENTS: usize = 64;

/// How Windows started (Kernel-Boot 27, `BootType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum BootKind {
    /// 0x0: a full boot, also every restart.
    Full,
    /// 0x1: fast startup (hybrid boot) after a shutdown.
    FastStartup,
    /// 0x2: resume from hibernation.
    Resume,
}

/// The boot the boot times belong to.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct BootInfo {
    #[serde(with = "time::serde::rfc3339")]
    #[cfg_attr(feature = "specta", specta(type = String))]
    pub started_at: OffsetDateTime,
    pub kind: Probe<BootKind>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BootRecord {
    pub(crate) info: BootInfo,
    pub(crate) total_ms: u32,
    pub(crate) main_ms: u32,
    pub(crate) post_ms: u32,
}

/// 100 ns intervals since 1601-01-01 UTC.
pub(crate) fn from_filetime(filetime: u64) -> Option<OffsetDateTime> {
    const UNIX_EPOCH: i128 = 116_444_736_000_000_000;
    OffsetDateTime::from_unix_timestamp_nanos((i128::from(filetime) - UNIX_EPOCH) * 100).ok()
}

fn time_at(values: &[Value], index: usize) -> Option<OffsetDateTime> {
    match values.get(index) {
        Some(Value::FileTime(filetime)) => from_filetime(*filetime),
        _ => None,
    }
}

fn uint_at(values: &[Value], index: usize) -> Option<u32> {
    match values.get(index) {
        Some(Value::UInt(value)) => Some(*value),
        _ => None,
    }
}

fn kind_of(boot_type: u32) -> ProbeResult<BootKind> {
    match boot_type {
        0 => Ok(BootKind::Full),
        1 => Ok(BootKind::FastStartup),
        2 => Ok(BootKind::Resume),
        other => Err(UnknownReason::Failed(format!("boot type {other:#x}"))),
    }
}

pub(crate) type KernelBoot = (OffsetDateTime, Option<u32>);

/// Kernel-Boot 27 events, newest first: when, and the raw boot type.
pub(crate) fn kernel_boots() -> ProbeResult<Vec<KernelBoot>> {
    let mut boots = Vec::new();
    eventlog::query(
        "System",
        KERNEL_BOOT,
        Direction::Newest,
        &KERNEL_PATHS,
        |values| {
            if let Some(at) = time_at(values, 0) {
                boots.push((at, uint_at(values, 1)));
            }
            boots.len() < KERNEL_EVENTS
        },
    )?;
    Ok(boots)
}

/// The type of the boot that ran from `start` to `end`: the newest
/// Kernel-Boot 27 event inside it. `boots` is newest first.
fn kind_between(
    boots: &[KernelBoot],
    start: OffsetDateTime,
    end: OffsetDateTime,
) -> ProbeResult<BootKind> {
    let (_, boot_type) = boots
        .iter()
        .find(|(at, _)| *at <= end && *at >= start - KIND_SLACK)
        .ok_or(UnknownReason::NotRecorded)?;
    kind_of(boot_type.ok_or_else(|| UnknownReason::Failed("BootType is missing".into()))?)
}

struct Times {
    start: OffsetDateTime,
    end: OffsetDateTime,
    total_ms: u32,
    main_ms: u32,
    post_ms: u32,
}

fn times(values: &[Value]) -> ProbeResult<Times> {
    let missing = |field: &str| UnknownReason::Failed(format!("event 100 has no {field}"));
    Ok(Times {
        start: time_at(values, 0).ok_or_else(|| missing("BootStartTime"))?,
        end: time_at(values, 1).ok_or_else(|| missing("BootEndTime"))?,
        total_ms: uint_at(values, 2).ok_or_else(|| missing("BootTime"))?,
        main_ms: uint_at(values, 3).ok_or_else(|| missing("MainPathBootTime"))?,
        post_ms: uint_at(values, 4).ok_or_else(|| missing("BootPostBootTime"))?,
    })
}

/// The boot times of the boot Windows is running now, or with `since` of
/// the first boot that started at or after it (06 §7). An older boot is
/// never used: it says nothing about the machine as it is now.
/// `NotRecorded` until Windows has written the event, which happens once
/// the machine has settled, and never while DPS is stopped.
pub(crate) fn read(since: Option<OffsetDateTime>) -> ProbeResult<BootRecord> {
    let boots = kernel_boots()?;
    let since = match since {
        Some(since) => since,
        None => current_start(&boots)? - KIND_SLACK,
    };
    let mut found = None;
    eventlog::query(
        PERFORMANCE,
        BOOT_EVENT,
        Direction::Oldest,
        &BOOT_PATHS,
        |values| {
            let parsed = times(values);
            if parsed.as_ref().is_ok_and(|times| times.start < since) {
                return true;
            }
            found = Some(parsed);
            false
        },
    )?;
    let Some(times) = found else {
        match services::is_running(DIAGNOSTIC_POLICY) {
            Ok(false) => log::warn!(
                "measure: no boot event for this boot; the Diagnostic Policy Service (DPS), which writes it, is not running"
            ),
            Ok(true) => log::info!("measure: Windows has not written the boot event yet"),
            Err(reason) => log::info!("measure: no boot event for this boot; DPS could not be read: {reason}"),
        }
        return Err(UnknownReason::NotRecorded);
    };
    let times = times?;
    if times.total_ms != times.main_ms.saturating_add(times.post_ms) {
        log::warn!(
            "measure: BootTime {} ms is not MainPathBootTime {} ms + BootPostBootTime {} ms",
            times.total_ms,
            times.main_ms,
            times.post_ms
        );
    }
    let kind = probe_in(
        "measure",
        "boot kind",
        kind_between(&boots, times.start, times.end),
    );
    Ok(BootRecord {
        info: BootInfo {
            started_at: times.start,
            kind,
        },
        total_ms: times.total_ms,
        main_ms: times.main_ms,
        post_ms: times.post_ms,
    })
}

/// Seconds since Windows last started, counting fast startup and resume
/// from hibernation as a start. The tick count alone is not enough because
/// it keeps running through fast startup.
pub(crate) fn since_start() -> ProbeResult<u64> {
    let started = current_start(&kernel_boots()?)?;
    Ok(u64::try_from((OffsetDateTime::now_utc() - started).whole_seconds()).unwrap_or(0))
}

/// When Windows last started: the newest Kernel-Boot 27 event.
fn current_start(boots: &[KernelBoot]) -> ProbeResult<OffsetDateTime> {
    let (started, _) = *boots.first().ok_or(UnknownReason::NotRecorded)?;
    // SAFETY: no arguments.
    let ticks = unsafe { GetTickCount64() };
    let now = OffsetDateTime::now_utc();
    let kernel_started = now - Duration::milliseconds(i64::try_from(ticks).unwrap_or(i64::MAX));
    if started < kernel_started - Duration::minutes(1) {
        // The System log no longer holds the event of this start.
        return Err(UnknownReason::NotRecorded);
    }
    Ok(started)
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn filetime_converts_to_utc() {
        assert_eq!(
            from_filetime(116_444_736_000_000_000),
            Some(datetime!(1970-01-01 0:00 UTC))
        );
        assert_eq!(
            from_filetime(116_444_736_000_000_000 + 10_000_000 * 86_400),
            Some(datetime!(1970-01-02 0:00 UTC))
        );
    }

    #[test]
    fn boot_kind_comes_from_the_event_inside_the_boot() {
        let boots = [
            (datetime!(2026-12-05 16:12:55 UTC), Some(1)),
            (datetime!(2026-12-04 17:48:45 UTC), Some(0)),
        ];
        let kind = |start, end| kind_between(&boots, start, end);
        assert_eq!(
            kind(
                datetime!(2026-12-04 17:48:40 UTC),
                datetime!(2026-12-04 17:50:00 UTC)
            ),
            Ok(BootKind::Full)
        );
        assert_eq!(
            kind(
                datetime!(2026-12-05 16:13:00 UTC),
                datetime!(2026-12-05 16:14:00 UTC)
            ),
            Ok(BootKind::FastStartup)
        );
        assert_eq!(
            kind(
                datetime!(2026-12-03 08:00:00 UTC),
                datetime!(2026-12-03 08:01:00 UTC)
            ),
            Err(UnknownReason::NotRecorded)
        );
        assert!(kind_of(7).is_err());
    }
}

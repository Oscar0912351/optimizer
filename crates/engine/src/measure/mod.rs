//! Passive measurement before and after (06). Reads counters for 30
//! seconds; writes nothing.

pub(crate) mod boot;
mod compare;
mod stats;

use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::{
    GetTickCount, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

pub use boot::{BootInfo, BootKind};
pub use compare::{compare, threshold, Comparison, Note, Verdict};

use crate::profile::{probe_in, PowerSource, Probe, ProbeResult, UnknownReason};
use crate::sys::pdh::{Counter, Query};
use crate::sys::services;

/// Samples per measurement, one a second (B13).
pub const SAMPLES: u32 = 30;
/// Fewer samples without user input than this makes the measurement
/// `disturbed` (06 §5).
pub const MIN_VALID_SAMPLES: u32 = 20;
/// Measurements taken earlier after a start get no verdict, and the after
/// measurement following a restart waits until then (06 §4.3, §5).
pub const SETTLED_UPTIME_S: u64 = 5 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Before,
    After,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum MeasureStatus {
    Ok,
    Disturbed,
    Skipped,
}

/// The metrics of 06 §3. Every one is better lower.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum MetricId {
    /// Processor utility in %.
    CpuIdle,
    /// DPC time in %.
    Dpc,
    /// Interrupt time in %.
    Interrupt,
    /// Memory in use in MB.
    MemUsed,
    /// Running processes.
    Processes,
    /// Running Win32 services.
    Services,
    /// Boot time in seconds.
    BootTotal,
    /// Boot time until the desktop shows, in seconds.
    BootMain,
    /// From the desktop until the machine has settled, in seconds.
    BootPost,
}

impl MetricId {
    pub const ALL: [MetricId; 9] = [
        MetricId::CpuIdle,
        MetricId::Dpc,
        MetricId::Interrupt,
        MetricId::MemUsed,
        MetricId::Processes,
        MetricId::Services,
        MetricId::BootTotal,
        MetricId::BootMain,
        MetricId::BootPost,
    ];

    pub fn is_boot(self) -> bool {
        matches!(
            self,
            MetricId::BootTotal | MetricId::BootMain | MetricId::BootPost
        )
    }
}

/// For counts and boot times the three are equal.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct MetricValue {
    pub median: f64,
    pub p25: f64,
    pub p75: f64,
}

impl MetricValue {
    fn single(value: f64) -> MetricValue {
        MetricValue {
            median: value,
            p25: value,
            p75: value,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Metric {
    pub id: MetricId,
    pub value: Probe<MetricValue>,
}

/// What the measurement was taken under (06 §5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Conditions {
    pub power_source: Probe<PowerSource>,
    /// Seconds since Windows last started, fast startup included.
    #[cfg_attr(feature = "specta", specta(type = Probe<specta_typescript::Number>))]
    pub uptime_s: Probe<u64>,
    pub samples_total: u32,
    /// Samples dropped because of mouse or keyboard input.
    pub samples_discarded: u32,
}

/// One measurement (06 §8).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Measurement {
    pub phase: Phase,
    #[serde(with = "time::serde::rfc3339")]
    #[cfg_attr(feature = "specta", specta(type = String))]
    pub started_at: OffsetDateTime,
    pub conditions: Conditions,
    pub status: MeasureStatus,
    /// One per `MetricId::ALL`, in that order.
    pub metrics: Vec<Metric>,
    /// The boot the boot metrics belong to.
    pub boot: Probe<BootInfo>,
}

impl Measurement {
    /// The user skipped the measurement (06 §4.1): nothing is known.
    pub fn skipped(phase: Phase, at: OffsetDateTime) -> Measurement {
        fn skipped<T>() -> Probe<T> {
            Probe::Unknown(UnknownReason::Skipped)
        }
        Measurement {
            phase,
            started_at: at,
            conditions: Conditions {
                power_source: skipped(),
                uptime_s: skipped(),
                samples_total: 0,
                samples_discarded: 0,
            },
            status: MeasureStatus::Skipped,
            metrics: MetricId::ALL
                .iter()
                .map(|&id| Metric {
                    id,
                    value: skipped(),
                })
                .collect(),
            boot: skipped(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum MeasureStep {
    /// Waiting before the after measurement: 10 s after applying, or until
    /// Windows has run for 5 minutes after a restart (06 §4.2, §4.3).
    Settling,
    /// Taking the 30 samples.
    Sampling,
    /// Counting processes and services and reading the boot time.
    Finishing,
}

/// Sent when sampling starts, once a second while it runs, and when it
/// finishes (01 §7, `measure://progress`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct MeasureProgress {
    pub step: MeasureStep,
    pub remaining_s: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum MeasureError {
    #[error("the measurement was cancelled")]
    Cancelled,
}

/// Cancels a running measurement from another thread. Waiting wakes up at
/// once when cancelled.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<(Mutex<bool>, Condvar)>);

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }

    pub fn cancel(&self) {
        let (flag, wake) = &*self.0;
        *flag.lock().unwrap_or_else(PoisonError::into_inner) = true;
        wake.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        *self.0 .0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Waits until `deadline`. `true` when cancelled first.
    fn wait_until(&self, deadline: Instant) -> bool {
        let (flag, wake) = &*self.0;
        let mut cancelled = flag.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if *cancelled {
                return true;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            cancelled = wake
                .wait_timeout(cancelled, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

const CPU: &str = r"\Processor Information(_Total)\% Processor Utility";
const DPC: &str = r"\Processor Information(_Total)\% DPC Time";
const INTERRUPT: &str = r"\Processor Information(_Total)\% Interrupt Time";
const AVAILABLE: &str = r"\Memory\Available MBytes";
const PROCESSES: &str = r"\System\Processes";

/// The samples of one metric, and the last reason a sample was missing.
struct Series {
    path: &'static str,
    counter: ProbeResult<Counter>,
    samples: Vec<f64>,
    error: Option<UnknownReason>,
}

impl Series {
    fn new(query: &ProbeResult<Query>, path: &'static str) -> Series {
        Series {
            path,
            counter: query
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|q| q.add(path)),
            samples: Vec::new(),
            error: None,
        }
    }

    fn read(&self, query: &ProbeResult<Query>) -> ProbeResult<f64> {
        let query = query.as_ref().map_err(Clone::clone)?;
        let counter = self.counter.as_ref().map_err(Clone::clone)?;
        query.value(*counter, self.path)
    }

    fn sample(&mut self, query: &ProbeResult<Query>, map: impl Fn(f64) -> ProbeResult<f64>) {
        match self.read(query).and_then(map) {
            Ok(value) => self.samples.push(value),
            Err(reason) => self.error = Some(reason),
        }
    }

    fn summary(&self) -> ProbeResult<MetricValue> {
        if let Some(value) = stats::summarise(&self.samples) {
            return Ok(value);
        }
        if let Some(reason) = &self.error {
            return Err(reason.clone());
        }
        if let Err(reason) = &self.counter {
            return Err(reason.clone());
        }
        Err(UnknownReason::Failed(
            "no sample without user input".to_owned(),
        ))
    }
}

fn total_memory_mb() -> ProbeResult<f64> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the structure is sized as the API requires.
    unsafe { GlobalMemoryStatusEx(&mut status)? };
    Ok(status.ullTotalPhys as f64 / (1024.0 * 1024.0))
}

/// `GetTickCount` of the last mouse or keyboard input in this session.
fn last_input() -> Option<u32> {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: the structure is sized as the API requires.
    if unsafe { GetLastInputInfo(&mut info) }.as_bool() {
        Some(info.dwTime)
    } else {
        log::warn!("measure: last input could not be read; the sample is discarded");
        None
    }
}

/// CPU time this process has used, in 100 ns.
fn own_cpu_time() -> Option<u64> {
    let (mut created, mut exited, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: the pseudo handle needs no closing; all four are outputs.
    unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    }
    .ok()?;
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some(ticks(kernel) + ticks(user))
}

fn metric(id: MetricId, result: ProbeResult<MetricValue>) -> Metric {
    let name = format!("{id:?}");
    Metric {
        id,
        value: probe_in("measure", &name, result),
    }
}

/// Measures the machine for 30 seconds (06 §3–§5). Boot times are those of
/// the newest boot, or with `boot_since` of the first boot that started at
/// or after it (06 §7). Reads only.
pub fn measure(
    phase: Phase,
    boot_since: Option<OffsetDateTime>,
    cancel: &Cancel,
    on_progress: impl FnMut(MeasureProgress),
) -> Result<Measurement, MeasureError> {
    run(phase, boot_since, SAMPLES, cancel, on_progress)
}

fn run(
    phase: Phase,
    boot_since: Option<OffsetDateTime>,
    samples: u32,
    cancel: &Cancel,
    mut on_progress: impl FnMut(MeasureProgress),
) -> Result<Measurement, MeasureError> {
    if cancel.is_cancelled() {
        return Err(MeasureError::Cancelled);
    }
    let started_at = OffsetDateTime::now_utc();
    let power_source = probe_in("measure", "power source", crate::profile::power_source());
    let uptime_s = probe_in("measure", "uptime", boot::since_start());
    let total_mb = total_memory_mb();

    let query = Query::open();
    let mut cpu = Series::new(&query, CPU);
    let mut dpc = Series::new(&query, DPC);
    let mut interrupt = Series::new(&query, INTERRUPT);
    let mut memory = Series::new(&query, AVAILABLE);
    let mut processes = Series::new(&query, PROCESSES);
    let collect = || {
        if let Ok(query) = &query {
            if let Err(reason) = query.collect() {
                log::warn!("measure: counters could not be collected: {reason}");
            }
        }
    };

    let own_start = own_cpu_time();
    collect();
    let start = Instant::now();
    // SAFETY: no arguments.
    let mut previous_tick = unsafe { GetTickCount() };
    let mut discarded = 0u32;
    on_progress(MeasureProgress {
        step: MeasureStep::Sampling,
        remaining_s: samples,
    });
    for second in 1..=samples {
        if cancel.wait_until(start + Duration::from_secs(u64::from(second))) {
            log::info!("measure: cancelled after {} s", second - 1);
            return Err(MeasureError::Cancelled);
        }
        collect();
        // SAFETY: no arguments.
        let now_tick = unsafe { GetTickCount() };
        let disturbed =
            last_input().is_none_or(|last| stats::had_input(previous_tick, now_tick, last));
        previous_tick = now_tick;
        if disturbed {
            discarded += 1;
        } else {
            for series in [&mut cpu, &mut dpc, &mut interrupt] {
                series.sample(&query, Ok);
            }
            memory.sample(&query, |available| {
                total_mb.clone().map(|total| total - available)
            });
        }
        on_progress(MeasureProgress {
            step: MeasureStep::Sampling,
            remaining_s: samples - second,
        });
    }
    let elapsed = start.elapsed();

    on_progress(MeasureProgress {
        step: MeasureStep::Finishing,
        remaining_s: 0,
    });
    processes.sample(&query, Ok);
    let running_services = services::running_count().map(|n| MetricValue::single(f64::from(n)));
    let boot = boot::read(boot_since);

    if let (Some(before), Some(after)) = (own_start, own_cpu_time()) {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
        let share = (after - before) as f64 / 1e7 / elapsed.as_secs_f64() / cores * 100.0;
        log::info!("measure: own CPU use while sampling {share:.3} % of the machine");
    }

    let valid = samples - discarded;
    let status = if valid < MIN_VALID_SAMPLES.min(samples) {
        MeasureStatus::Disturbed
    } else {
        MeasureStatus::Ok
    };
    if discarded > 0 {
        log::info!("measure: {discarded} of {samples} samples had user input");
    }
    let metrics = vec![
        metric(MetricId::CpuIdle, cpu.summary()),
        metric(MetricId::Dpc, dpc.summary()),
        metric(MetricId::Interrupt, interrupt.summary()),
        metric(MetricId::MemUsed, memory.summary()),
        metric(MetricId::Processes, processes.summary()),
        metric(MetricId::Services, running_services),
    ];
    let mut measurement = Measurement {
        phase,
        started_at,
        conditions: Conditions {
            power_source,
            uptime_s,
            samples_total: samples,
            samples_discarded: discarded,
        },
        status,
        metrics,
        boot: Probe::Unknown(UnknownReason::NotRecorded),
    };
    set_boot(&mut measurement, boot);
    Ok(measurement)
}

/// Puts the boot times into a measurement, replacing any there.
fn set_boot(measurement: &mut Measurement, boot: ProbeResult<boot::BootRecord>) {
    let seconds = |ms: fn(&boot::BootRecord) -> u32| {
        boot.clone()
            .map(|record| MetricValue::single(f64::from(ms(&record)) / 1000.0))
    };
    measurement.metrics.retain(|m| !m.id.is_boot());
    measurement.metrics.extend([
        metric(MetricId::BootTotal, seconds(|r| r.total_ms)),
        metric(MetricId::BootMain, seconds(|r| r.main_ms)),
        metric(MetricId::BootPost, seconds(|r| r.post_ms)),
    ]);
    measurement.boot = probe_in("measure", "boot", boot.map(|record| record.info));
}

/// Whether the boot times are still missing because Windows had not
/// written the event when the measurement was taken (06 §7).
pub fn boot_missing(measurement: &Measurement) -> bool {
    measurement.status != MeasureStatus::Skipped
        && matches!(measurement.boot, Probe::Unknown(UnknownReason::NotRecorded))
}

/// Reads the boot times again for a measurement taken before Windows wrote
/// the event: "filled in the next time the report opens" (06 §7). `since`
/// is the same as when it was measured. Reads only.
pub fn refresh_boot(measurement: &mut Measurement, since: Option<OffsetDateTime>) {
    if boot_missing(measurement) {
        set_boot(measurement, boot::read(since));
    }
}

/// What the after measurement waits for first (06 §4.2, §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settle {
    /// Stopped services and processes are gone after this many seconds.
    Seconds(u64),
    /// Windows has run for `SETTLED_UPTIME_S` since it started.
    Uptime,
}

/// Waits before an after measurement and reports the seconds left once a
/// second (`Settling`). An unknown uptime does not wait. Reads only.
pub fn settle(
    settle: Settle,
    cancel: &Cancel,
    mut on_progress: impl FnMut(MeasureProgress),
) -> Result<(), MeasureError> {
    let wait = match settle {
        Settle::Seconds(seconds) => seconds,
        Settle::Uptime => match uptime_s() {
            Ok(uptime) => SETTLED_UPTIME_S.saturating_sub(uptime),
            Err(reason) => {
                log::info!("settle: the time since the start is unknown ({reason}); measuring now");
                0
            }
        },
    };
    let start = Instant::now();
    for waited in 0..wait {
        on_progress(MeasureProgress {
            step: MeasureStep::Settling,
            remaining_s: u32::try_from(wait - waited).unwrap_or(u32::MAX),
        });
        if cancel.wait_until(start + Duration::from_secs(waited + 1)) {
            return Err(MeasureError::Cancelled);
        }
    }
    if cancel.is_cancelled() {
        return Err(MeasureError::Cancelled);
    }
    Ok(())
}

/// Seconds since Windows last started, fast startup included (06 §5). The
/// after measurement following a restart waits for `SETTLED_UPTIME_S`.
pub fn uptime_s() -> ProbeResult<u64> {
    boot::since_start()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancelled_measurement_stops_before_sampling() {
        let cancel = Cancel::new();
        cancel.cancel();
        let started = Instant::now();
        let result = measure(Phase::Before, None, &cancel, |_| {});
        assert_eq!(result, Err(MeasureError::Cancelled));
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn settling_counts_down_and_stops_when_cancelled() {
        let mut left = Vec::new();
        assert_eq!(
            settle(Settle::Seconds(2), &Cancel::new(), |p| left
                .push(p.remaining_s)),
            Ok(())
        );
        assert_eq!(left, [2, 1]);

        let cancel = Cancel::new();
        cancel.cancel();
        let started = Instant::now();
        assert_eq!(
            settle(Settle::Seconds(60), &cancel, |_| {}),
            Err(MeasureError::Cancelled)
        );
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn cancelling_wakes_a_running_measurement() {
        let cancel = Cancel::new();
        let other = cancel.clone();
        let started = Instant::now();
        let waker = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1_500));
            other.cancel();
        });
        let mut progress = Vec::new();
        let result = measure(Phase::Before, None, &cancel, |p| progress.push(p));
        waker.join().unwrap();
        assert_eq!(result, Err(MeasureError::Cancelled));
        assert!(started.elapsed() < Duration::from_secs(3));
        assert_eq!(progress.first().map(|p| p.remaining_s), Some(SAMPLES));
    }

    /// Reads the real counters for three seconds. Reads only.
    #[test]
    fn a_short_measurement_reads_every_metric() {
        let mut progress = Vec::new();
        let m = run(Phase::Before, None, 3, &Cancel::new(), |p| progress.push(p)).unwrap();
        assert_eq!(
            m.metrics.iter().map(|m| m.id).collect::<Vec<_>>(),
            MetricId::ALL
        );
        assert_eq!(progress.len(), 5);
        assert_eq!(
            progress.last().map(|p| p.step),
            Some(MeasureStep::Finishing)
        );
        let value = |id| m.metrics.iter().find(|m| m.id == id).unwrap().value.clone();
        for id in [MetricId::Processes, MetricId::Services] {
            assert!(value(id).known().is_some_and(|v| v.median > 0.0), "{id:?}");
        }
        if m.conditions.samples_discarded < 3 {
            for id in [
                MetricId::CpuIdle,
                MetricId::Dpc,
                MetricId::Interrupt,
                MetricId::MemUsed,
            ] {
                assert!(value(id).is_known(), "{id:?}: {:?}", value(id));
            }
        }
        // 06 §11: without elevation the boot time is unknown, not an error.
        if !crate::sys::token::is_elevated() {
            assert_eq!(
                value(MetricId::BootTotal),
                Probe::Unknown(UnknownReason::NeedsElevation)
            );
        }
        assert!(m.conditions.uptime_s.is_known());
    }
}

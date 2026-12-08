//! `ossi-opt`: the engine without a UI, for development and testing. Results
//! go to stdout as JSON; progress and log lines go to stderr.

use std::io::Write;
use std::process::ExitCode;

use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand, ValueEnum};
use log::{Level, Log, Metadata, Record};
use ossi_engine::apply;
use ossi_engine::catalog::Catalog;
use ossi_engine::measure::{self, Cancel, Comparison, Measurement, Phase};
use ossi_engine::ops::{SystemOps, SystemReader, WindowsRestorePoints};
use ossi_engine::planner::{self, PlanKind, Preferences};
use ossi_engine::reboot::{self, WindowsMachine, WindowsReopener};
use ossi_engine::run::{ItemStatus, Run, RunState};
use ossi_engine::scan::{self, ScanResult};
use ossi_engine::store::Store;
use ossi_engine::ComScope;
use time::OffsetDateTime;

#[derive(Parser)]
#[command(
    name = "ossi-opt",
    version = ossi_engine::VERSION,
    about = "OSSI Optimizer engine from the command line",
    arg_required_else_help = true
)]
struct Cli {
    /// Also log why fields are unknown, not only failures.
    #[arg(long, short, global = true)]
    verbose: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Scan this PC (read-only) and print the system profile with the state
    /// of every tweak in the catalogue.
    Scan {
        /// One line instead of indented JSON.
        #[arg(long)]
        compact: bool,
    },
    /// Build both plans (read-only) and print them.
    Plan {
        /// Plan from a file written by `scan` instead of scanning now.
        #[arg(long)]
        scan: Option<PathBuf>,
        /// Deselections as JSON: `{"excluded": ["<tweak id>", ...]}`.
        #[arg(long)]
        preferences: Option<PathBuf>,
        /// Deselect a tweak, or one startup app as `<tweak>/<entry>`.
        #[arg(long)]
        exclude: Vec<String>,
        /// One line instead of indented JSON.
        #[arg(long)]
        compact: bool,
    },
    /// Apply a plan (05). Writes to Windows: needs elevation and `--yes`.
    /// `--dry-run` goes through every step without writing.
    Apply {
        #[arg(long, value_enum, default_value_t = PlanArg::Optimized)]
        plan: PlanArg,
        /// Deselect a tweak, or one startup app as `<tweak>/<entry>`.
        #[arg(long)]
        exclude: Vec<String>,
        /// Read again and show what would be written; writes nothing.
        #[arg(long)]
        dry_run: bool,
        /// Dry run from a file written by `scan` instead of scanning now.
        #[arg(long, requires = "dry_run")]
        scan: Option<PathBuf>,
        /// Confirm the write. Without it only `--dry-run` runs.
        #[arg(long)]
        yes: bool,
        /// Measure for 30 seconds before applying and again 10 seconds
        /// after (06 §4.1, §4.2). After a restart, `resume` measures.
        #[arg(long, conflicts_with = "dry_run")]
        measure: bool,
        /// Do not open the app once after the restart (B31).
        #[arg(long, conflicts_with = "dry_run")]
        no_reopen: bool,
        #[arg(long)]
        compact: bool,
    },
    /// Confirm a run after the restart or sign-out it waited for (05 §8.3),
    /// then take the after measurement once Windows has run for 5 minutes
    /// (06 §4.3). The one-time task starts this. Needs elevation.
    Resume {
        /// The run (see `history`). Without it, the newest run that waits.
        run: Option<String>,
        /// Confirm only; do not wait for the after measurement.
        #[arg(long)]
        no_measure: bool,
        #[arg(long)]
        compact: bool,
    },
    /// Restart Windows now without forcing programs to close (05 §8.1).
    /// Needs `--yes`.
    Restart {
        #[arg(long)]
        yes: bool,
    },
    /// Turn the one-time task after the restart on or off for the run that
    /// waits for a restart (B31). Needs elevation.
    Reopen {
        run: String,
        #[arg(long, conflicts_with = "on", required_unless_present = "on")]
        off: bool,
        #[arg(long)]
        on: bool,
        #[arg(long)]
        compact: bool,
    },
    /// Undo a run, some of its tweaks, or everything the app owns (05 §10).
    /// Writes to Windows: needs elevation and `--yes`.
    Undo {
        /// The run to undo (see `history`).
        #[arg(required_unless_present = "all", conflicts_with = "all")]
        run: Option<String>,
        /// Only these tweaks of the run. Undoing one tweak also deselects it.
        #[arg(long)]
        only: Vec<String>,
        /// "Restore original anyway" for one tweak changed by something else.
        #[arg(long, requires = "only")]
        force: bool,
        /// Everything the app owns, newest run first.
        #[arg(long)]
        all: bool,
        #[arg(long)]
        yes: bool,
        #[arg(long)]
        compact: bool,
    },
    /// List the runs, newest first (read-only).
    History {
        /// Print one whole run instead.
        #[arg(long)]
        run: Option<String>,
        #[arg(long)]
        compact: bool,
    },
    /// Measure this PC passively for 30 seconds (read-only) and print the measurement.
    Measure {
        #[arg(long, value_enum, default_value_t = PhaseArg::Before)]
        phase: PhaseArg,
        /// Take the boot time of the first boot that started at or after
        /// this RFC 3339 time instead of the newest boot.
        #[arg(long, value_parser = parse_time)]
        boot_since: Option<OffsetDateTime>,
        /// Compare with an earlier measurement (a file written by `measure`)
        /// and print both the measurement and the comparison.
        #[arg(long)]
        against: Option<PathBuf>,
        /// One line instead of indented JSON.
        #[arg(long)]
        compact: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum PlanArg {
    Optimized,
    AllIn,
}

#[derive(Clone, Copy, ValueEnum)]
enum PhaseArg {
    Before,
    After,
}

fn parse_time(text: &str) -> Result<OffsetDateTime, String> {
    OffsetDateTime::parse(text, &time::format_description::well_known::Rfc3339)
        .map_err(|error| format!("not an RFC 3339 time: {error}"))
}

/// A file from `measure`, with or without a comparison.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum MeasureFile {
    Compared { measurement: Measurement },
    Plain(Measurement),
}

#[derive(serde::Serialize)]
struct Compared<'a> {
    measurement: &'a Measurement,
    comparisons: Vec<Comparison>,
}

/// A text file in UTF-8 or UTF-16 LE.
fn read_text(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("{} could not be read: {error}", path.display()))?;
    // Windows PowerShell's `>` writes UTF-16 LE with a BOM; UTF-8 may have one.
    let text = match bytes.strip_prefix(&[0xFF, 0xFE]) {
        Some(utf16) => String::from_utf16_lossy(
            &utf16
                .chunks(2)
                .map(|pair| u16::from_le_bytes([pair[0], *pair.get(1).unwrap_or(&0)]))
                .collect::<Vec<_>>(),
        ),
        None => String::from_utf8_lossy(&bytes).into_owned(),
    };
    Ok(text.trim_start_matches('\u{feff}').to_owned())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path, what: &str) -> Result<T, String> {
    serde_json::from_str(&read_text(path)?)
        .map_err(|error| format!("{} is not {what}: {error}", path.display()))
}

fn read_measurement(path: &Path) -> Result<Measurement, String> {
    let file: MeasureFile = read_json(path, "a measurement")?;
    Ok(match file {
        MeasureFile::Compared { measurement } | MeasureFile::Plain(measurement) => measurement,
    })
}

fn run_measure(
    phase: PhaseArg,
    boot_since: Option<OffsetDateTime>,
    against: Option<&Path>,
    compact: bool,
) -> ExitCode {
    let before = match against.map(read_measurement).transpose() {
        Ok(before) => before,
        Err(message) => {
            eprintln!("[error] {message}");
            return ExitCode::from(2);
        }
    };
    let phase = match phase {
        PhaseArg::Before => Phase::Before,
        PhaseArg::After => Phase::After,
    };
    let result = measure::measure(phase, boot_since, &Cancel::new(), |progress| {
        eprintln!(
            "measure: {:?}, {} s left",
            progress.step, progress.remaining_s
        );
    });
    match result {
        Ok(measurement) => {
            eprintln!(
                "measure: {:?}, {} of {} samples discarded",
                measurement.status,
                measurement.conditions.samples_discarded,
                measurement.conditions.samples_total
            );
            match before {
                Some(before) => print_json(
                    &Compared {
                        comparisons: measure::compare(&before, &measurement),
                        measurement: &measurement,
                    },
                    compact,
                ),
                None => print_json(&measurement, compact),
            }
        }
        Err(error) => {
            eprintln!("[error] {error}");
            print_json(&error, compact);
            ExitCode::from(2)
        }
    }
}

fn embedded_catalog() -> Result<Catalog, ExitCode> {
    Catalog::embedded().map_err(|errors| {
        for error in errors {
            eprintln!("[error] catalogue: {error}");
        }
        ExitCode::FAILURE
    })
}

fn run_scan(catalog: &Catalog, compact: bool) -> Result<ScanResult, ExitCode> {
    let result = scan::scan(catalog, |progress| {
        eprintln!(
            "scan: {:?} ({}/{})",
            progress.step, progress.completed, progress.total
        );
    });
    match result {
        Ok(result) => {
            eprintln!("scan: done in {} ms", result.duration_ms);
            Ok(result)
        }
        Err(error) => {
            eprintln!("[error] {error}");
            print_json(&error, compact);
            Err(ExitCode::from(2))
        }
    }
}

fn run_plan(
    scan: Option<&Path>,
    preferences: Option<&Path>,
    exclude: Vec<String>,
    compact: bool,
) -> ExitCode {
    let catalog = match embedded_catalog() {
        Ok(catalog) => catalog,
        Err(code) => return code,
    };
    let mut prefs = match preferences.map(|p| read_json::<Preferences>(p, "preferences")) {
        None => Preferences::default(),
        Some(Ok(prefs)) => prefs,
        Some(Err(message)) => {
            eprintln!("[error] {message}");
            return ExitCode::from(2);
        }
    };
    prefs.excluded.extend(exclude);
    let result = match scan {
        Some(path) => match read_json::<ScanResult>(path, "a scan") {
            Ok(result) => result,
            Err(message) => {
                eprintln!("[error] {message}");
                return ExitCode::from(2);
            }
        },
        None => match run_scan(&catalog, compact) {
            Ok(result) => result,
            Err(code) => return code,
        },
    };
    if result.catalog_version != catalog.version {
        eprintln!(
            "[error] the scan is from catalogue version {}, this build has {}; scan again",
            result.catalog_version, catalog.version
        );
        return ExitCode::from(2);
    }
    let plans = planner::build_plans(&result, &catalog, &prefs);
    eprintln!(
        "plan: optimized {} tweaks, all in {} tweaks",
        plans.optimized.summary.count, plans.all_in.summary.count
    );
    print_json(&plans, compact)
}

fn fail(message: impl std::fmt::Display, error: &impl serde::Serialize, compact: bool) -> ExitCode {
    eprintln!("[error] {message}");
    print_json(error, compact);
    ExitCode::from(2)
}

#[allow(clippy::too_many_arguments)]
fn run_apply(
    plan: PlanArg,
    exclude: Vec<String>,
    dry_run: bool,
    scan_file: Option<&Path>,
    yes: bool,
    measure: bool,
    no_reopen: bool,
    compact: bool,
) -> ExitCode {
    if !dry_run && !yes {
        eprintln!("[error] apply writes to Windows; add --yes to confirm, or use --dry-run");
        return ExitCode::from(2);
    }
    let kind = match plan {
        PlanArg::Optimized => PlanKind::Optimized,
        PlanArg::AllIn => PlanKind::AllIn,
    };
    let catalog = match embedded_catalog() {
        Ok(catalog) => catalog,
        Err(code) => return code,
    };
    let _com = ComScope::enter();
    let result = match scan_file {
        Some(path) => match read_json::<ScanResult>(path, "a scan") {
            Ok(result) => result,
            Err(message) => {
                eprintln!("[error] {message}");
                return ExitCode::from(2);
            }
        },
        None => match run_scan(&catalog, compact) {
            Ok(result) => result,
            Err(code) => return code,
        },
    };
    for warning in apply::warnings(&result.profile) {
        eprintln!("[warn] {warning:?}");
    }
    if dry_run {
        let store = match Store::existing() {
            Ok(store) => store,
            Err(error) => return fail(&error, &error, compact),
        };
        let mut reader = SystemReader::new(&result.profile);
        return match apply::dry_run(
            store.as_ref(),
            &catalog,
            &mut reader,
            &result,
            kind,
            &exclude,
        ) {
            Ok(dry) => print_json(&dry, compact),
            Err(error) => fail(&error, &error, compact),
        };
    }
    let store = match Store::system() {
        Ok(store) => store,
        Err(error) => return fail(&error, &error, compact),
    };
    let before = if measure {
        match take_measurement(Phase::Before, None) {
            Ok(before) => Some(before),
            Err(code) => return code,
        }
    } else {
        None
    };
    let mut sys = SystemOps::new(&result.profile);
    let outcome = apply::apply(
        &store,
        &catalog,
        &mut sys,
        &mut WindowsRestorePoints,
        &result,
        kind,
        &exclude,
        &Cancel::new(),
        |update| {
            if let apply::ApplyUpdate::Progress(progress) = update {
                if progress.status != ItemStatus::Writing {
                    eprintln!(
                        "apply: {}/{} {} {:?}",
                        progress.index, progress.total, progress.tweak, progress.status
                    );
                }
            }
        },
    );
    let run = match outcome {
        Ok(run) => run,
        Err(error) => return fail(&error, &error, compact),
    };
    eprintln!("apply: run {} is {:?}", run.id, run.state);
    if let Some(before) = before {
        if let Err(error) = apply::record_measurement(&store, &run.id, before) {
            return fail(&error, &error, compact);
        }
    }
    match run.state {
        RunState::PendingReboot => {
            match reboot::set_reopen(&store, &mut reopener(), &run.id, !no_reopen) {
                Ok(reopen) => eprintln!(
                    "apply: restart Windows to finish (`ossi-opt restart --yes`); after the restart: {:?}",
                    reopen.state
                ),
                Err(error) => return fail(&error, &error, compact),
            }
        }
        _ if measure => {
            // 06 §4.2: stopped services and processes are gone after 10 s.
            std::thread::sleep(std::time::Duration::from_secs(10));
            let after = match take_measurement(Phase::After, None) {
                Ok(after) => after,
                Err(code) => return code,
            };
            if let Err(error) = apply::record_measurement(&store, &run.id, after) {
                return fail(&error, &error, compact);
            }
        }
        _ => {}
    }
    print_run(&store, &run.id, compact)
}

/// The task starts `ossi-opt resume <run>` (05 §8.2).
fn reopener() -> WindowsReopener {
    WindowsReopener::new(|run| format!("resume {run}"))
}

/// A run as stored, with the comparison when both measurements exist.
fn print_run(store: &Store, id: &str, compact: bool) -> ExitCode {
    #[derive(serde::Serialize)]
    struct Report<'a> {
        run: &'a Run,
        comparisons: Option<Vec<Comparison>>,
    }
    match store.run(id) {
        Ok(Some(run)) => {
            let comparisons = match (&run.measurements.before, &run.measurements.after) {
                (Some(before), Some(after)) => Some(measure::compare(before, after)),
                _ => None,
            };
            print_json(
                &Report {
                    run: &run,
                    comparisons,
                },
                compact,
            )
        }
        Ok(None) => {
            eprintln!("[error] there is no run {id}");
            ExitCode::from(2)
        }
        Err(error) => fail(&error, &error, compact),
    }
}

fn take_measurement(
    phase: Phase,
    boot_since: Option<OffsetDateTime>,
) -> Result<Measurement, ExitCode> {
    measure::measure(phase, boot_since, &Cancel::new(), |progress| {
        if progress.remaining_s % 10 == 0 {
            eprintln!(
                "measure: {:?}, {} s left",
                progress.step, progress.remaining_s
            );
        }
    })
    .map_err(|error| {
        eprintln!("[error] {error}");
        ExitCode::from(2)
    })
}

fn run_resume(run: Option<&str>, no_measure: bool, compact: bool) -> ExitCode {
    let catalog = match embedded_catalog() {
        Ok(catalog) => catalog,
        Err(code) => return code,
    };
    let _com = ComScope::enter();
    let store = match Store::system() {
        Ok(store) => store,
        Err(error) => return fail(&error, &error, compact),
    };
    let id = match run {
        Some(id) => id.to_owned(),
        None => match reboot::waiting(&store) {
            Ok(Some(run)) => run.id,
            Ok(None) => {
                eprintln!("resume: no run waits for a restart, a sign-out or Windows");
                return print_json(&Option::<Run>::None, compact);
            }
            Err(error) => return fail(&error, &error, compact),
        },
    };
    let result = match run_scan(&catalog, compact) {
        Ok(result) => result,
        Err(code) => return code,
    };
    let mut sys = SystemOps::new(&result.profile);
    let confirmation = match reboot::confirm(
        &store,
        &catalog,
        &mut sys,
        &mut WindowsMachine,
        &result.profile,
        &id,
    ) {
        Ok(confirmation) => confirmation,
        Err(error) => return fail(&error, &error, compact),
    };
    for change in &confirmation.changes {
        eprintln!(
            "resume: {} {:?} -> {:?}",
            change.tweak, change.from, change.to
        );
    }
    match &confirmation.restart {
        reboot::Restart::Done => {}
        reboot::Restart::NotFull => eprintln!(
            "resume: Windows was shut down, not restarted; fast startup does not finish the changes. Restart instead."
        ),
        other => eprintln!("resume: waiting for a restart ({other:?})"),
    }
    if let Err(error) = reboot::tidy(&store, &mut reopener()) {
        return fail(&error, &error, compact);
    }
    let run = confirmation.run;
    if !no_measure && run.confirmed_at.is_some() {
        let since = run.finished_at;
        let after = match run.measurements.after.clone() {
            Some(mut after) if measure::boot_missing(&after) => {
                measure::refresh_boot(&mut after, since);
                (!measure::boot_missing(&after)).then_some(after)
            }
            Some(_) => None,
            None => {
                wait_until_settled();
                match take_measurement(Phase::After, since) {
                    Ok(after) => Some(after),
                    Err(code) => return code,
                }
            }
        };
        if let Some(after) = after {
            if let Err(error) = apply::record_measurement(&store, &run.id, after) {
                return fail(&error, &error, compact);
            }
        }
    }
    print_run(&store, &run.id, compact)
}

/// 06 §4.3: the after measurement following a restart starts once Windows
/// has run for 5 minutes, and says how long is left.
fn wait_until_settled() {
    loop {
        let uptime = match measure::uptime_s() {
            Ok(uptime) => uptime,
            Err(reason) => {
                eprintln!("resume: the time since the start is unknown ({reason}); measuring now");
                return;
            }
        };
        let Some(left) = measure::SETTLED_UPTIME_S
            .checked_sub(uptime)
            .filter(|&s| s > 0)
        else {
            return;
        };
        eprintln!("resume: measuring in {left} s, once Windows has run for 5 minutes");
        std::thread::sleep(std::time::Duration::from_secs(left.min(30)));
    }
}

fn run_restart(yes: bool) -> ExitCode {
    if !yes {
        eprintln!("[error] restart restarts Windows now; add --yes to confirm");
        return ExitCode::from(2);
    }
    match reboot::restart_now() {
        Ok(()) => {
            eprintln!("restart: Windows is restarting");
            ExitCode::SUCCESS
        }
        Err(error) => fail(&error, &error, false),
    }
}

fn run_reopen(run: &str, on: bool, compact: bool) -> ExitCode {
    let _com = ComScope::enter();
    let store = match Store::system() {
        Ok(store) => store,
        Err(error) => return fail(&error, &error, compact),
    };
    match reboot::set_reopen(&store, &mut reopener(), run, on) {
        Ok(reopen) => print_json(&reopen, compact),
        Err(error) => fail(&error, &error, compact),
    }
}

fn run_undo(
    run: Option<&str>,
    only: Vec<String>,
    force: bool,
    yes: bool,
    compact: bool,
) -> ExitCode {
    if !yes {
        eprintln!("[error] undo writes to Windows; add --yes to confirm");
        return ExitCode::from(2);
    }
    let catalog = match embedded_catalog() {
        Ok(catalog) => catalog,
        Err(code) => return code,
    };
    let _com = ComScope::enter();
    let result = match run_scan(&catalog, compact) {
        Ok(result) => result,
        Err(code) => return code,
    };
    let store = match Store::system() {
        Ok(store) => store,
        Err(error) => return fail(&error, &error, compact),
    };
    let mut sys = SystemOps::new(&result.profile);
    let report = match run {
        Some(id) => {
            let only = (!only.is_empty()).then_some(only.as_slice());
            apply::undo(&store, &catalog, &mut sys, id, only, force)
        }
        None => apply::undo_all(&store, &catalog, &mut sys),
    };
    let report = match report {
        Ok(report) => report,
        Err(error) => return fail(&error, &error, compact),
    };
    if let Err(error) = reboot::tidy(&store, &mut reopener()) {
        return fail(&error, &error, compact);
    }
    print_json(&report, compact)
}

fn run_history(run: Option<&str>, compact: bool) -> ExitCode {
    let store = match Store::existing() {
        Ok(Some(store)) => store,
        Ok(None) => return print_json(&Vec::<ossi_engine::run::RunSummary>::new(), compact),
        Err(error) => return fail(&error, &error, compact),
    };
    match run {
        Some(id) => match store.run(id) {
            Ok(Some(run)) => print_json(&run, compact),
            Ok(None) => {
                eprintln!("[error] there is no run {id}");
                ExitCode::from(2)
            }
            Err(error) => fail(&error, &error, compact),
        },
        None => match apply::history(&store) {
            Ok(runs) => print_json(&runs, compact),
            Err(error) => fail(&error, &error, compact),
        },
    }
}

struct StderrLog {
    level: Level,
}

impl Log for StderrLog {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!(
                "[{}] {}",
                record.level().as_str().to_ascii_lowercase(),
                record.args()
            );
        }
    }

    fn flush(&self) {}
}

fn print_json(value: &impl serde::Serialize, compact: bool) -> ExitCode {
    let text = if compact {
        serde_json::to_string(value)
    } else {
        serde_json::to_string_pretty(value)
    };
    match text {
        Ok(text) => {
            let mut stdout = std::io::stdout().lock();
            if writeln!(stdout, "{text}").is_err() {
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("[error] output could not be serialised: {error}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let level = if cli.verbose {
        Level::Info
    } else {
        Level::Warn
    };
    let logger: &'static StderrLog = Box::leak(Box::new(StderrLog { level }));
    if log::set_logger(logger).is_ok() {
        log::set_max_level(level.to_level_filter());
    }

    match cli.command {
        Command::Scan { compact } => {
            let catalog = match embedded_catalog() {
                Ok(catalog) => catalog,
                Err(code) => return code,
            };
            match run_scan(&catalog, compact) {
                Ok(result) => print_json(&result, compact),
                Err(code) => code,
            }
        }
        Command::Plan {
            scan,
            preferences,
            exclude,
            compact,
        } => run_plan(scan.as_deref(), preferences.as_deref(), exclude, compact),
        Command::Apply {
            plan,
            exclude,
            dry_run,
            scan,
            yes,
            measure,
            no_reopen,
            compact,
        } => run_apply(
            plan,
            exclude,
            dry_run,
            scan.as_deref(),
            yes,
            measure,
            no_reopen,
            compact,
        ),
        Command::Resume {
            run,
            no_measure,
            compact,
        } => run_resume(run.as_deref(), no_measure, compact),
        Command::Restart { yes } => run_restart(yes),
        Command::Reopen {
            run,
            off: _,
            on,
            compact,
        } => run_reopen(&run, on, compact),
        Command::Undo {
            run,
            only,
            force,
            all: _,
            yes,
            compact,
        } => run_undo(run.as_deref(), only, force, yes, compact),
        Command::History { run, compact } => run_history(run.as_deref(), compact),
        Command::Measure {
            phase,
            boot_since,
            against,
            compact,
        } => run_measure(phase, boot_since, against.as_deref(), compact),
    }
}

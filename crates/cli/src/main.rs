//! `ossi-opt`: the engine without a UI, for development and testing. Results
//! go to stdout as JSON; progress and log lines go to stderr.

use std::io::Write;
use std::process::ExitCode;

use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand, ValueEnum};
use log::{Level, Log, Metadata, Record};
use ossi_engine::catalog::Catalog;
use ossi_engine::measure::{self, Cancel, Comparison, Measurement, Phase};
use ossi_engine::planner::{self, Preferences};
use ossi_engine::scan::{self, ScanResult};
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
        Command::Measure {
            phase,
            boot_since,
            against,
            compact,
        } => run_measure(phase, boot_since, against.as_deref(), compact),
    }
}

//! `ossi-opt`: the engine without a UI, for development and testing. Results
//! go to stdout as JSON; progress and log lines go to stderr.

use std::io::Write;
use std::process::ExitCode;

use std::path::{Path, PathBuf};

use clap::{Parser, Subcommand, ValueEnum};
use log::{Level, Log, Metadata, Record};
use ossi_engine::measure::{self, Cancel, Comparison, Measurement, Phase};
use ossi_engine::profile;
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
    /// Scan this PC (read-only) and print the system profile.
    Scan {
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

fn read_measurement(path: &Path) -> Result<Measurement, String> {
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
    let file: MeasureFile = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("{} is not a measurement: {error}", path.display()))?;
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
            let result = profile::scan(|progress| {
                eprintln!(
                    "scan: {:?} ({}/{})",
                    progress.step, progress.completed, progress.total
                );
            });
            match result {
                Ok(profile) => {
                    eprintln!("scan: done in {} ms", profile.duration_ms);
                    print_json(&profile, compact)
                }
                Err(error) => {
                    eprintln!("[error] {error}");
                    print_json(&error, compact);
                    ExitCode::from(2)
                }
            }
        }
        Command::Measure {
            phase,
            boot_since,
            against,
            compact,
        } => run_measure(phase, boot_since, against.as_deref(), compact),
    }
}

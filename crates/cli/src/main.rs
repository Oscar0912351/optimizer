//! `ossi-opt`: the engine without a UI, for development and testing. Results
//! go to stdout as JSON; progress and log lines go to stderr.

use std::io::Write;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use log::{Level, Log, Metadata, Record};
use ossi_engine::profile;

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
    }
}

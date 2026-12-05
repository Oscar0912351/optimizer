//! `ossi-opt`: the engine without a UI, for development and testing.

use clap::Parser;

#[derive(Parser)]
#[command(
    name = "ossi-opt",
    version = ossi_engine::VERSION,
    about = "OSSI Optimizer engine from the command line",
    arg_required_else_help = true
)]
struct Cli {}

fn main() {
    let Cli {} = Cli::parse();
}

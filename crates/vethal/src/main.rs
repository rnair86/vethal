//! Vethal command-line entry point.

mod data_dir;
// Wired into `sync` and `serve` in later milestones; expect is limited to non-test builds.
#[cfg_attr(not(test), expect(dead_code))]
mod git_project;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;

use crate::data_dir::resolve_data_dir;

#[derive(Debug, Parser)]
struct Cli {
    /// Directory where Vethal stores local data.
    #[arg(long, value_name = "DIR")]
    data_dir: Option<PathBuf>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let env_data_dir = std::env::var_os("VETHAL_DATA_DIR");

    match resolve_data_dir(cli.data_dir.as_deref(), env_data_dir.as_deref()) {
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

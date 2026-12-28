//! The `carbide` command line: checking and running `.cb` programs.

mod cli;
mod diagnostic;
mod standalone;

use crate::cli::Cli;
use std::process::ExitCode;

fn main() -> ExitCode {
    Cli::execute()
}

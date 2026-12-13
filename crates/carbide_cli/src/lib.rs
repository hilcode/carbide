//! The `carbide` command line: checking and running `.cb` programs.
mod command;
mod error;
mod standalone;

pub use command::{Command, UsageError};
pub use error::CliError;
pub use standalone::Standalone;

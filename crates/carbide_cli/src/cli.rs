use crate::diagnostic::{Diagnostic, Escaped};
use crate::standalone::{MainResult, Standalone};
use clap::{Error as ClapError, Parser, Subcommand};
use std::fmt::{Display, Formatter, Result as FmtResult};
use std::fs::read_to_string;
use std::io::{stderr, stdout, BufWriter, Error as IoError, ErrorKind, Result as IoResult, StdoutLock, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The command line made no sense.
const EXIT_USAGE_ERROR: u8 = 2;

/// Check and run Carbide programs.
#[derive(Debug, Parser)]
#[command(name = "carbide", bin_name = "carbide", version)]
pub(crate) struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, PartialEq, Eq, Subcommand)]
enum Command {
    /// Parse and type-check a program
    Check {
        /// The `.cb` file
        program_path: PathBuf,
    },
    /// Check, compile, and run a program, and print the result of `main`
    Run {
        /// The `.cb` file
        program_path: PathBuf,
    },
}

/// What is written to standard output.
#[derive(Debug, Clone, Copy)]
enum OutputKind {
    Result,
    HelpOrVersion,
}

impl Display for OutputKind {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(match self {
            Self::Result => "result",
            Self::HelpOrVersion => "output",
        })
    }
}

impl Cli {
    /// Does what the command line asks for.
    pub(crate) fn execute() -> ExitCode {
        match Self::try_parse() {
            Ok(Self {
                command: Command::Check { program_path },
            }) => Self::process(&program_path, |source: &str| Standalone::check(source).map(|_| None)),
            Ok(Self {
                command: Command::Run { program_path },
            }) => Self::process(&program_path, |source: &str| Standalone::run(source).map(Some)),
            Err(error) => Self::answer_without_command(&error),
        }
    }

    /// Shows the help or version that was asked for, or what is wrong with the command line.
    fn answer_without_command(error: &ClapError) -> ExitCode {
        if error.use_stderr() {
            // Nothing is left to tell the user with if standard error cannot be written.
            let _ = error.print();
            ExitCode::from(EXIT_USAGE_ERROR)
        } else {
            Self::finish_writing(error.print(), OutputKind::HelpOrVersion)
        }
    }

    /// Reads the program, applies `action` to its source, and reports the outcome. `action` gives the result to print
    /// on success, if any.
    fn process(program_path: &Path, action: impl FnOnce(&str) -> Result<Option<MainResult>, Diagnostic>) -> ExitCode {
        let source: String = match read_to_string(program_path) {
            Ok(source) => source,
            Err(error) => {
                let message: String = format!("cannot read `{}`: {error}", program_path.display());
                Self::report(&format_args!("carbide: {}", Escaped::new(&message)));
                return ExitCode::FAILURE;
            }
        };
        match action(&source) {
            Ok(result) => {
                let written: IoResult<()> = result.map_or(Ok(()), |result: MainResult| Self::write_result(&result));
                Self::finish_writing(written, OutputKind::Result)
            }
            Err(diagnostic) => {
                Self::report(&diagnostic.render(program_path, &source));
                ExitCode::FAILURE
            }
        }
    }

    /// Writes `result` to standard output, on a line of its own.
    fn write_result(result: &MainResult) -> IoResult<()> {
        let mut output: BufWriter<StdoutLock<'_>> = BufWriter::new(stdout().lock());
        result
            .print(&mut output)
            .and_then(|()| writeln!(output))
            .and_then(|()| output.flush())
    }

    /// The exit code after writing to standard output.
    fn finish_writing(written: IoResult<()>, output_kind: OutputKind) -> ExitCode {
        let Err(error): IoResult<()> = written else {
            return ExitCode::SUCCESS;
        };
        if let Some(message) = Self::write_failure_message(&error, output_kind) {
            Self::report(&message);
        }
        ExitCode::FAILURE
    }

    /// What to tell the user about a failure to write to standard output, if anything. When the reader of the output
    /// went away, as in `carbide run x.cb | head -0`, there is nothing to say.
    fn write_failure_message(error: &IoError, output_kind: OutputKind) -> Option<String> {
        (error.kind() != ErrorKind::BrokenPipe).then(|| format!("carbide: cannot write the {output_kind}: {error}"))
    }

    fn report(message: &impl Display) {
        // `eprintln!` would panic. Nothing is left to tell the user with if standard error cannot be written, and the
        // exit code still says that there was a failure.
        let _ = writeln!(stderr(), "{message}");
    }
}

#[cfg(test)]
mod tests {
    use super::{Cli, Command, OutputKind};
    use clap::error::ErrorKind as ClapErrorKind;
    use clap::{CommandFactory, Error as ClapError, Parser};
    use std::ffi::OsString;
    use std::io::{Error as IoError, ErrorKind};
    use std::path::PathBuf;

    impl Command {
        fn parse(arguments: &[&str]) -> Result<Self, ClapErrorKind> {
            let arguments: Vec<OsString> = ["carbide"].iter().chain(arguments).map(OsString::from).collect();
            Cli::try_parse_from(arguments)
                .map(|cli: Cli| cli.command)
                .map_err(|error: ClapError| error.kind())
        }
    }

    #[test]
    fn test_the_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn test_check_and_run() {
        let program_path: PathBuf = PathBuf::from("a.cb");
        let check: Command = Command::Check {
            program_path: program_path.clone(),
        };
        assert_eq!(Command::parse(&["check", "a.cb"]), Ok(check));
        assert_eq!(Command::parse(&["run", "a.cb"]), Ok(Command::Run { program_path }));
    }

    #[test]
    fn test_wrong_command_lines() {
        let missing_command: ClapErrorKind = ClapErrorKind::DisplayHelpOnMissingArgumentOrSubcommand;
        assert_eq!(Command::parse(&[]), Err(missing_command));
        assert_eq!(
            Command::parse(&["build", "a.cb"]),
            Err(ClapErrorKind::InvalidSubcommand)
        );
        assert_eq!(Command::parse(&["run"]), Err(ClapErrorKind::MissingRequiredArgument));
        assert_eq!(
            Command::parse(&["check", "a.cb", "b.cb"]),
            Err(ClapErrorKind::UnknownArgument)
        );
    }

    #[test]
    fn test_a_closed_pipe_is_not_reported() {
        let error: IoError = IoError::from(ErrorKind::BrokenPipe);
        assert_eq!(Cli::write_failure_message(&error, OutputKind::Result), None);
    }

    #[test]
    fn test_other_write_failures_are_reported() {
        let message: Option<String> = Cli::write_failure_message(&IoError::other("disk full"), OutputKind::Result);
        assert_eq!(message.as_deref(), Some("carbide: cannot write the result: disk full"));
    }
}

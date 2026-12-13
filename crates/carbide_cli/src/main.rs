use carbide_cli::{CliError, Command, Standalone, UsageError};
use std::env::args_os;
use std::fs::read_to_string;
use std::io::{self, ErrorKind, Write};
use std::path::Path;
use std::process::ExitCode;

const EXIT_PROGRAM_ERROR: u8 = 1;
const EXIT_USAGE_ERROR: u8 = 2;

fn main() -> ExitCode {
    let arguments: Result<Vec<String>, UsageError> = args_os()
        .skip(1)
        .map(|argument| {
            argument
                .into_string()
                .map_err(|raw| UsageError::NotUnicode(raw.to_string_lossy().into_owned()))
        })
        .collect();
    match arguments.and_then(Command::parse) {
        Ok(Command::Check { program_path }) => execute(&program_path, |source| Standalone::check(source).map(|_| None)),
        Ok(Command::Run { program_path }) => execute(&program_path, |source| Standalone::run(source).map(Some)),
        Err(error) => usage_failure(&error),
    }
}

/// Reads the program, applies `action` to its source, and reports the outcome. `action` returns the text to print
/// on success, if any.
fn execute(program_path: &Path, action: impl FnOnce(&str) -> Result<Option<String>, CliError>) -> ExitCode {
    let program_name: String = program_path.display().to_string();
    let source: String = match read_to_string(program_path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("carbide: cannot read `{program_name}`: {error}");
            return ExitCode::from(EXIT_PROGRAM_ERROR);
        }
    };
    match action(&source) {
        Ok(output) => match output.map_or(Ok(()), |text| writeln!(io::stdout(), "{text}")) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                if let Some(message) = write_failure_message(&error) {
                    eprintln!("{message}");
                }
                ExitCode::from(EXIT_PROGRAM_ERROR)
            }
        },
        Err(error) => {
            eprintln!("{}", error.render(&program_name, &source));
            ExitCode::from(EXIT_PROGRAM_ERROR)
        }
    }
}

fn usage_failure(error: &UsageError) -> ExitCode {
    eprintln!("carbide: {error}\n\n{}", Command::USAGE);
    ExitCode::from(EXIT_USAGE_ERROR)
}

/// What to tell the user about a failure to write the result, if anything. When the reader of the output went away,
/// for example in `carbide run x.cb | head -0`, there is nothing to say.
fn write_failure_message(error: &io::Error) -> Option<String> {
    (error.kind() != ErrorKind::BrokenPipe).then(|| format!("carbide: cannot write the result: {error}"))
}

#[cfg(test)]
mod tests {
    use super::write_failure_message;
    use std::io::{Error, ErrorKind};

    #[test]
    fn test_a_closed_pipe_is_not_reported() {
        assert_eq!(write_failure_message(&Error::from(ErrorKind::BrokenPipe)), None);
    }

    #[test]
    fn test_other_write_failures_are_reported() {
        let message: String = write_failure_message(&Error::other("disk full")).unwrap();
        assert_eq!(message, "carbide: cannot write the result: disk full");
    }
}

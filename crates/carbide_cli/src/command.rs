use std::path::PathBuf;
use thiserror::Error;

/// What the command line asks `carbide` to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Parse and type-check a program.
    Check { program_path: PathBuf },
    /// Check, compile, and run a program, and print the result of its `main` function.
    Run { program_path: PathBuf },
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UsageError {
    #[error("no command given")]
    MissingCommand,
    #[error("unknown command `{0}`")]
    UnknownCommand(String),
    #[error("`{command}` needs the path of a `.cb` file")]
    MissingProgramPath { command: String },
    #[error("unexpected argument `{0}`")]
    UnexpectedArgument(String),
    #[error("argument `{0}` is not valid Unicode")]
    NotUnicode(String),
}

impl Command {
    pub const USAGE: &'static str = "Usage:\n  carbide check <file.cb>   Parse and type-check a program\n  carbide run <file.cb>     Check, compile, and run a program, and print the result of `main`";

    /// Interprets the arguments that follow the name of the executable.
    pub fn parse<I: IntoIterator<Item = String>>(arguments: I) -> Result<Self, UsageError> {
        let mut arguments: I::IntoIter = arguments.into_iter();
        let command: String = arguments.next().ok_or(UsageError::MissingCommand)?;
        let constructor: fn(PathBuf) -> Self = match command.as_str() {
            "check" => |program_path| Self::Check { program_path },
            "run" => |program_path| Self::Run { program_path },
            _ => return Err(UsageError::UnknownCommand(command)),
        };
        let program_path: PathBuf = arguments
            .next()
            .map(PathBuf::from)
            .ok_or(UsageError::MissingProgramPath { command })?;
        if let Some(extra) = arguments.next() {
            return Err(UsageError::UnexpectedArgument(extra));
        }
        Ok(constructor(program_path))
    }
}

#[cfg(test)]
mod tests {
    use super::{Command, UsageError};
    use std::path::PathBuf;

    fn parse(arguments: &[&str]) -> Result<Command, UsageError> {
        Command::parse(arguments.iter().map(|argument| (*argument).to_owned()))
    }

    #[test]
    fn test_check_and_run() {
        let program_path: PathBuf = PathBuf::from("a.cb");
        assert_eq!(
            parse(&["check", "a.cb"]),
            Ok(Command::Check {
                program_path: program_path.clone()
            })
        );
        assert_eq!(parse(&["run", "a.cb"]), Ok(Command::Run { program_path }));
    }

    #[test]
    fn test_missing_command() {
        assert_eq!(parse(&[]), Err(UsageError::MissingCommand));
    }

    #[test]
    fn test_unknown_command() {
        assert_eq!(
            parse(&["build", "a.cb"]),
            Err(UsageError::UnknownCommand("build".to_owned()))
        );
    }

    #[test]
    fn test_missing_program_path() {
        let missing: UsageError = UsageError::MissingProgramPath {
            command: "run".to_owned(),
        };
        assert_eq!(parse(&["run"]), Err(missing));
    }

    #[test]
    fn test_unexpected_argument() {
        assert_eq!(
            parse(&["check", "a.cb", "b.cb"]),
            Err(UsageError::UnexpectedArgument("b.cb".to_owned()))
        );
    }
}

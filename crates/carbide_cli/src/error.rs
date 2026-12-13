use carbide_checker::CheckError;
use carbide_compiler::CompileError;
use carbide_parser::{ParseError, Span};
use carbide_vm::{PrintError, VmError};
use thiserror::Error;
use unicode_width::UnicodeWidthChar;

/// Why a program could not be checked or run.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum CliError {
    #[error("{0}")]
    Parse(#[from] ParseError),
    #[error("{0}")]
    Check(#[from] CheckError),
    #[error("{0}")]
    Compile(#[from] CompileError),
    #[error("runtime error: {0}")]
    Runtime(#[from] VmError),
    #[error("{0}")]
    Print(#[from] PrintError),
}

impl CliError {
    /// Where in the source the error is, for the errors that are about source text.
    fn span(&self) -> Option<Span> {
        match self {
            Self::Parse(error) => Some(error.span()),
            Self::Check(error) => Some(error.span()),
            Self::Compile(_) | Self::Runtime(_) | Self::Print(_) => None,
        }
    }

    /// The error as `path:line:column: error: message`, followed by the offending line of `source` with the
    /// error underlined. Errors that are not about source text have neither location nor excerpt.
    #[must_use]
    pub fn render(&self, program_name: &str, source: &str) -> String {
        let Some(span) = self.span() else {
            return format!("{program_name}: error: {}", self.message());
        };
        let (line, column): (u32, u32) = (span.start().line(), span.start().column());
        let header: String = format!("{program_name}:{line}:{column}: error: {}", self.message());
        let Some(source_line) = source.lines().nth(line as usize - 1) else {
            return header;
        };
        let end_column: u32 = if span.end().line() == line {
            span.end().column()
        } else {
            u32::MAX
        };
        format!("{header}\n{}", Self::excerpt(source_line, line, column, end_column))
    }

    /// The message without the location that its `Display` form starts with.
    fn message(&self) -> String {
        match self {
            Self::Parse(error) => error.kind().to_string(),
            Self::Check(error) => error.kind().to_string(),
            other => other.to_string(),
        }
    }

    fn excerpt(source_line: &str, line: u32, column: u32, end_column: u32) -> String {
        let gutter: String = format!("{line} | ");
        let padding: String = " ".repeat(gutter.len() - 2);
        let indent: String = source_line
            .chars()
            .take(column as usize - 1)
            .map(|character: char| match character {
                '\t' => "\t".to_owned(),
                other => " ".repeat(other.width().unwrap_or(0)),
            })
            .collect();
        let line_end_column: u32 = u32::try_from(source_line.chars().count()).map_or(u32::MAX, |count| count + 1);
        let underlined_characters: usize = end_column.min(line_end_column).saturating_sub(column) as usize;
        let width: usize = source_line
            .chars()
            .skip(column as usize - 1)
            .take(underlined_characters)
            .map(|character: char| character.width().unwrap_or(0))
            .sum::<usize>()
            .max(1);
        format!(
            "{padding}|\n{gutter}{source_line}\n{padding}| {indent}{}",
            "^".repeat(width)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::CliError;
    use carbide_checker::{CheckError, CheckErrorKind};
    use carbide_compiler::CompileError;
    use carbide_parser::{ParseError, ParseErrorKind, SourcePosition, Span};
    use carbide_vm::VmError;

    fn span(line: u32, start: u32, end_line: u32, end: u32) -> Span {
        Span::new(SourcePosition::new(line, start), SourcePosition::new(end_line, end))
    }

    #[test]
    fn test_parse_error_with_excerpt() {
        let error: CliError = ParseError::new(ParseErrorKind::UnexpectedClosingParenthesis, span(2, 3, 2, 4)).into();
        assert_eq!(
            error.render("a.cb", "(a)\n  ) b"),
            "a.cb:2:3: error: Unexpected `)`\n  |\n2 |   ) b\n  |   ^"
        );
    }

    #[test]
    fn test_check_error_underlines_the_whole_span() {
        let error: CliError = CheckError::new(CheckErrorKind::NoMatchArms, span(1, 2, 1, 7)).into();
        assert_eq!(
            error.render("a.cb", "(match)"),
            "a.cb:1:2: error: A `match` needs at least one arm\n  |\n1 | (match)\n  |  ^^^^^"
        );
    }

    #[test]
    fn test_multi_line_span_is_underlined_to_the_end_of_its_first_line() {
        let error: CliError = CheckError::new(CheckErrorKind::NoMatchArms, span(1, 2, 2, 3)).into();
        assert!(error.render("a.cb", "(match\n x)").ends_with("1 | (match\n  |  ^^^^^"));
    }

    #[test]
    fn test_tabs_in_the_indent_are_kept_so_the_caret_lines_up() {
        let error: CliError = ParseError::new(ParseErrorKind::UnexpectedClosingParenthesis, span(1, 3, 1, 4)).into();
        assert!(error.render("a.cb", "\t\t)").ends_with("| \t\t^"));
    }

    #[test]
    fn test_wide_characters_take_two_columns() {
        let error: CliError = ParseError::new(ParseErrorKind::UnexpectedClosingParenthesis, span(1, 4, 1, 5)).into();
        assert!(error
            .render("a.cb", "(日本)")
            .ends_with("| \u{20}\u{20}\u{20}\u{20}\u{20}^"));
        let wide_span: CliError = ParseError::new(ParseErrorKind::UnclosedList, span(1, 2, 1, 4)).into();
        assert!(wide_span.render("a.cb", "(日本)").ends_with("|  ^^^^"));
    }

    #[test]
    fn test_span_beyond_the_source_has_no_excerpt() {
        let error: CliError = ParseError::new(ParseErrorKind::UnclosedList, span(5, 1, 5, 2)).into();
        assert_eq!(error.render("a.cb", ""), "a.cb:5:1: error: This `(` is never closed");
    }

    #[test]
    fn test_errors_without_a_location() {
        let compile: CliError = CompileError::EntryFunctionNotFound("main".to_owned()).into();
        assert_eq!(
            compile.render("a.cb", ""),
            "a.cb: error: The program has no function 'main' to run"
        );
        let runtime: CliError = VmError::DivideByZero.into();
        assert_eq!(
            runtime.render("a.cb", ""),
            "a.cb: error: runtime error: Division by zero"
        );
    }
}

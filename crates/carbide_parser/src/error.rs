use crate::nesting_limit::NestingLimit;
use crate::span::Span;
use crate::symbol::Keyword;
use crate::symbol::Symbol;
use smol_str::SmolStr;
use std::fmt::Display;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use thiserror::Error;

/// Why source text could not be parsed, and where.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{span}: {kind}")]
pub struct ParseError {
    kind: ParseErrorKind,
    span: Span,
}

impl ParseError {
    #[must_use]
    pub const fn new(kind: ParseErrorKind, span: Span) -> Self {
        Self { kind, span }
    }

    #[must_use]
    pub const fn kind(&self) -> &ParseErrorKind {
        &self.kind
    }

    #[must_use]
    pub const fn span(&self) -> Span {
        self.span
    }
}

/// What a form is, as an error message says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormDescription {
    Literal,
    Name,
    ReservedWord,
    FieldAccess,
    Unit,
    List,
}

impl Display for FormDescription {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(match self {
            Self::Literal => "a literal",
            Self::Name => "a name",
            Self::ReservedWord => "a reserved word",
            Self::FieldAccess => "a field access",
            Self::Unit => "`()`",
            Self::List => "a list",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ParseErrorKind {
    #[error("Unterminated string literal; write a line break as `\\n`")]
    UnterminatedString,

    #[error("Unterminated character literal; write a line break as `\\n`")]
    UnterminatedCharacter,

    #[error("A character literal must contain exactly one character")]
    CharacterLiteralLength,

    #[error("A string or character literal must be followed by whitespace, a parenthesis, or the end of the text")]
    UnseparatedLiteral,

    #[error("Invalid escape sequence `{0}`")]
    InvalidEscape(SmolStr),

    #[error("Malformed number `{0}`")]
    MalformedNumber(SmolStr),

    #[error("Number `{0}` needs a type suffix, such as `i32` or `f64`")]
    MissingNumberSuffix(SmolStr),

    #[error("Number `{0}` is out of range for its type")]
    NumberOutOfRange(SmolStr),

    #[error("`{0}` is not a valid name")]
    InvalidName(SmolStr),

    #[error("This `(` is never closed")]
    UnclosedList,

    #[error("Nesting is more than {maximum} levels deep (open lists, or fields chained in one field access)")]
    NestingTooDeep { maximum: NestingLimit },

    #[error("Unexpected `)`")]
    UnexpectedClosingParenthesis,

    #[error("Expected {expected}, found {found}")]
    Expected {
        expected: &'static str,
        found: FormDescription,
    },

    #[error("Malformed form, expected `{usage}`")]
    MalformedForm { usage: &'static str },

    #[error("`{0}` is a reserved word")]
    ReservedWord(Keyword),

    #[error("`{0}` must start with an uppercase letter, as types and constructors do")]
    NotCapitalized(Symbol),

    #[error("`{0}` must not start with an uppercase letter, as only types and constructors do")]
    Capitalized(Symbol),

    #[error("`{0}` is qualified, but an unqualified name is required here")]
    QualifiedName(Symbol),
}

#[cfg(test)]
mod tests {
    use super::FormDescription;
    use super::ParseError;
    use super::ParseErrorKind;
    use crate::span::SourcePosition;
    use crate::span::Span;

    #[test]
    fn test_error_display_includes_location() {
        let span: Span = Span::new(SourcePosition::new(2, 5), SourcePosition::new(2, 6));
        let error: ParseError = ParseError::new(ParseErrorKind::UnexpectedClosingParenthesis, span);
        assert_eq!(error.to_string(), "2:5: Unexpected `)`");
        assert_eq!(error.kind(), &ParseErrorKind::UnexpectedClosingParenthesis);
        assert_eq!(error.span(), span);
    }

    #[test]
    fn test_expected_message_describes_what_was_found() {
        let cases: [(FormDescription, &str); 6] = [
            (FormDescription::Literal, "a literal"),
            (FormDescription::Name, "a name"),
            (FormDescription::ReservedWord, "a reserved word"),
            (FormDescription::FieldAccess, "a field access"),
            (FormDescription::Unit, "`()`"),
            (FormDescription::List, "a list"),
        ];
        for (found, text) in cases {
            let kind: ParseErrorKind = ParseErrorKind::Expected {
                expected: "a type name",
                found,
            };
            assert_eq!(kind.to_string(), format!("Expected a type name, found {text}"));
        }
    }
}

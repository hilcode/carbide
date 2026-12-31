use crate::syntax::QualifiedVariant;
use carbide_types::FoldKind;
use carbide_types::NameError;
use carbide_types::Span;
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
    Void,
    List,
}

impl Display for FormDescription {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(match self {
            Self::Literal => "a literal",
            Self::Name => "a name",
            Self::ReservedWord => "a reserved word",
            Self::FieldAccess => "a field access",
            Self::Void => "`()`",
            Self::List => "a list",
        })
    }
}

/// What may stand where something else was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpectedForm {
    Definition,
    NewTypeName,
    StructName,
    FieldName,
    EnumName,
    VariantName,
    FunctionName,
    ParameterName,
    TypeName,
    VariableName,
    VariableOrConstructor,
    FunctionOrConstructor,
    ConstructorName,
    Pattern,
    TypeConstructorName,
}

impl Display for ExpectedForm {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(match self {
            Self::Definition => "a `new-type`, `struct`, `enum`, or `function` definition",
            Self::NewTypeName => "a new-type name",
            Self::StructName => "a struct name",
            Self::FieldName => "a field name",
            Self::EnumName => "an enum name",
            Self::VariantName => "a variant name",
            Self::FunctionName => "a function name",
            Self::ParameterName => "a parameter name",
            Self::TypeName => "a type name",
            Self::VariableName => "a variable name",
            Self::VariableOrConstructor => "a variable or constructor",
            Self::FunctionOrConstructor => "a function or constructor name",
            Self::ConstructorName => "a constructor name",
            Self::Pattern => "a pattern",
            Self::TypeConstructorName => "the name of a type constructor",
        })
    }
}

/// How a form that has the wrong shape should be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormUsage {
    NewType,
    Struct,
    Field,
    Enum,
    Variant,
    Function,
    Parameter,
    Let,
    Binding,
    If,
    Match,
    Arm,
    AppliedType,
    List,
    Empty,
    OptionSome,
    OptionNone,
    Map,
    Fold(FoldKind),
}

impl Display for FormUsage {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(match self {
            Self::NewType => "(new-type Name Type)",
            Self::Struct => "(struct Name (field Type)...)",
            Self::Field => "(field Type)",
            Self::Enum => "(enum Name (Variant Type...)...)",
            Self::Variant => "(Name Type...)",
            Self::Function => "(function name ((parameter Type)...) ReturnType body)",
            Self::Parameter => "(name Type)",
            Self::Let => "(let ((name value)...) body)",
            Self::Binding => "(name value)",
            Self::If => "(if condition consequent alternative)",
            Self::Match => "(match scrutinee (pattern body)...)",
            Self::Arm => "(pattern body)",
            Self::AppliedType => "(Constructor Type...)",
            Self::List => "(list element...)",
            Self::Empty => "(empty Type)",
            Self::OptionSome => "(Option::Some value)",
            Self::OptionNone => "(Option::None Type)",
            Self::Map => "(List::map function list)",
            Self::Fold(FoldKind::List) => "(List::fold function initial list)",
            Self::Fold(FoldKind::Set) => "(Set::fold function initial set)",
            Self::Fold(FoldKind::Map) => "(Map::fold function initial map)",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ParseErrorKind {
    #[error("The text starts with a byte order mark; save it as UTF-8 without one")]
    ByteOrderMark,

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

    #[error("Number `{0}` needs a digit before its decimal point, as in `0.5f64`")]
    MissingIntegerDigits(SmolStr),

    #[error("Number `{0}` needs a type suffix, such as `i32` or `f64`")]
    MissingNumberSuffix(SmolStr),

    #[error("Number `{0}` is out of range for its type")]
    NumberOutOfRange(SmolStr),

    #[error("`{word}` is not a valid field access: {reason}")]
    InvalidFieldAccess { word: SmolStr, reason: NameError },

    /// A word breaks the rules for the kind of name that stands where it does.
    #[error(transparent)]
    Name(#[from] NameError),

    #[error("The source text needs more nodes than the limit allows")]
    TooManyNodes,

    #[error("This `(` is never closed")]
    UnclosedList,

    #[error("Unexpected `)`")]
    UnexpectedClosingParenthesis,

    #[error("Expected {expected}, found {found}")]
    Expected {
        expected: ExpectedForm,
        found: FormDescription,
    },

    #[error("Malformed form, expected `{usage}`")]
    MalformedForm { usage: FormUsage },

    #[error("`{0}` is qualified, but an unqualified name is required here")]
    QualifiedName(QualifiedVariant),
    #[error("`{0}` is a built-in function, and cannot be used here")]
    BuiltinAsName(String),
}

impl ParseErrorKind {
    /// This kind of error, found at `span`.
    pub(crate) const fn at(self, span: Span) -> ParseError {
        ParseError { kind: self, span }
    }

    pub(crate) fn malformed_number(word: &str) -> Self {
        Self::MalformedNumber(SmolStr::new(word))
    }

    pub(crate) fn number_out_of_range(word: &str) -> Self {
        Self::NumberOutOfRange(SmolStr::new(word))
    }
}

#[cfg(test)]
mod tests {
    use super::ExpectedForm;
    use super::FormDescription;
    use super::FormUsage;
    use super::ParseError;
    use super::ParseErrorKind;
    use carbide_types::FoldKind;
    use carbide_types::SourcePosition;
    use carbide_types::Span;

    #[test]
    fn test_error_display_includes_location() {
        let span: Span = Span::new(SourcePosition::new(2, 5), SourcePosition::new(2, 6));
        let error: ParseError = ParseErrorKind::UnexpectedClosingParenthesis.at(span);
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
            (FormDescription::Void, "`()`"),
            (FormDescription::List, "a list"),
        ];
        for (found, text) in cases {
            let kind: ParseErrorKind = ParseErrorKind::Expected {
                expected: ExpectedForm::TypeName,
                found,
            };
            assert_eq!(kind.to_string(), format!("Expected a type name, found {text}"));
        }
    }

    #[test]
    fn test_expected_form_messages() {
        let cases: [(ExpectedForm, &str); 15] = [
            (
                ExpectedForm::Definition,
                "a `new-type`, `struct`, `enum`, or `function` definition",
            ),
            (ExpectedForm::NewTypeName, "a new-type name"),
            (ExpectedForm::StructName, "a struct name"),
            (ExpectedForm::FieldName, "a field name"),
            (ExpectedForm::EnumName, "an enum name"),
            (ExpectedForm::VariantName, "a variant name"),
            (ExpectedForm::FunctionName, "a function name"),
            (ExpectedForm::ParameterName, "a parameter name"),
            (ExpectedForm::TypeName, "a type name"),
            (ExpectedForm::VariableName, "a variable name"),
            (ExpectedForm::VariableOrConstructor, "a variable or constructor"),
            (ExpectedForm::FunctionOrConstructor, "a function or constructor name"),
            (ExpectedForm::ConstructorName, "a constructor name"),
            (ExpectedForm::Pattern, "a pattern"),
            (ExpectedForm::TypeConstructorName, "the name of a type constructor"),
        ];
        for (value, text) in cases {
            assert_eq!(value.to_string(), text);
        }
    }

    #[test]
    fn test_form_usage_messages() {
        let cases: [(FormUsage, &str); 21] = [
            (FormUsage::NewType, "(new-type Name Type)"),
            (FormUsage::Struct, "(struct Name (field Type)...)"),
            (FormUsage::Field, "(field Type)"),
            (FormUsage::Enum, "(enum Name (Variant Type...)...)"),
            (FormUsage::Variant, "(Name Type...)"),
            (
                FormUsage::Function,
                "(function name ((parameter Type)...) ReturnType body)",
            ),
            (FormUsage::Parameter, "(name Type)"),
            (FormUsage::Let, "(let ((name value)...) body)"),
            (FormUsage::Binding, "(name value)"),
            (FormUsage::If, "(if condition consequent alternative)"),
            (FormUsage::Match, "(match scrutinee (pattern body)...)"),
            (FormUsage::Arm, "(pattern body)"),
            (FormUsage::AppliedType, "(Constructor Type...)"),
            (FormUsage::List, "(list element...)"),
            (FormUsage::Empty, "(empty Type)"),
            (FormUsage::OptionSome, "(Option::Some value)"),
            (FormUsage::OptionNone, "(Option::None Type)"),
            (FormUsage::Map, "(List::map function list)"),
            (FormUsage::Fold(FoldKind::List), "(List::fold function initial list)"),
            (FormUsage::Fold(FoldKind::Set), "(Set::fold function initial set)"),
            (FormUsage::Fold(FoldKind::Map), "(Map::fold function initial map)"),
        ];
        for (value, text) in cases {
            assert_eq!(value.to_string(), text);
        }
    }
}

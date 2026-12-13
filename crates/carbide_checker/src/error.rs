use carbide_ast::{Builtin, Depth, FunctionName, HigherOrder, VariableName};
use carbide_parser::Span;
use carbide_types::{FieldName, VariantName};
use smol_str::SmolStr;
use thiserror::Error;

/// Why a syntax tree is not a valid program, and where.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{span}: {kind}")]
pub struct CheckError {
    kind: CheckErrorKind,
    span: Span,
}

impl CheckError {
    #[must_use]
    pub const fn new(kind: CheckErrorKind, span: Span) -> Self {
        Self { kind, span }
    }

    /// Fails unless `found` arguments or sub-patterns are given where `callee` takes `expected`.
    pub(crate) fn require_argument_count(callee: &str, expected: usize, found: usize, span: Span) -> Result<(), Self> {
        if expected == found {
            return Ok(());
        }
        let kind: CheckErrorKind = CheckErrorKind::ArgumentCount {
            callee: SmolStr::new(callee),
            expected,
            found,
        };
        Err(Self::new(kind, span))
    }

    #[must_use]
    pub const fn kind(&self) -> &CheckErrorKind {
        &self.kind
    }

    #[must_use]
    pub const fn span(&self) -> Span {
        self.span
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CheckErrorKind {
    #[error("The expression is nested more than {maximum} levels deep")]
    ExpressionTooDeep { maximum: Depth },
    #[error("Type `{0}` is already defined")]
    DuplicateType(SmolStr),
    #[error("`{0}` is built into the language and cannot be the name of a type")]
    ReservedTypeName(SmolStr),
    #[error("Type `{0}` is not defined")]
    UnknownType(SmolStr),
    #[error("Type `{type_constructor}` takes {expected} type argument(s), found {found}")]
    TypeArgumentCount {
        type_constructor: SmolStr,
        expected: usize,
        found: usize,
    },
    #[error("`(empty Type)` needs a `List`, `Map`, or `Set` type, found `{0}`")]
    NotACollectionType(SmolStr),
    #[error(
        "`Option::Some` and `Option::None` match values of an `Option` type, but the matched value has type `{0}`"
    )]
    NotAnOption(SmolStr),
    #[error("Type `{0}` contains itself, directly or indirectly")]
    RecursiveType(SmolStr),
    #[error("Struct `{struct_name}` has the field `{field_name}` more than once")]
    DuplicateField {
        struct_name: SmolStr,
        field_name: FieldName,
    },
    #[error("Enum `{enum_name}` has the variant `{variant_name}` more than once")]
    DuplicateVariant {
        enum_name: SmolStr,
        variant_name: VariantName,
    },
    #[error("`{type_name}` has more than {limit} {members}")]
    TooManyMembers {
        type_name: SmolStr,
        members: &'static str,
        limit: usize,
    },
    #[error("Function `{0}` is already defined")]
    DuplicateFunction(FunctionName),
    #[error("`{0}` is a built-in function and cannot be defined again")]
    BuiltinRedefinition(FunctionName),
    #[error("Function `{function_name}` has the parameter `{parameter_name}` more than once")]
    DuplicateParameter {
        function_name: FunctionName,
        parameter_name: VariableName,
    },
    #[error(
        "Host function `{function_name}` cannot use the type `{type_name}`: only primitive types, and new-types of \
         them, can cross to the host"
    )]
    UnsupportedHostType {
        function_name: FunctionName,
        type_name: SmolStr,
    },
    #[error("Variable `{0}` is not defined")]
    UnknownVariable(VariableName),
    #[error("Variable `{0}` is already defined, and a name cannot be defined twice at once")]
    VariableAlreadyDefined(VariableName),
    #[error("Function `{0}` is not defined")]
    UnknownFunction(FunctionName),
    #[error("Constructor `{0}` is not defined")]
    UnknownConstructor(SmolStr),
    #[error("Enum `{enum_name}` has no variant `{variant_name}`")]
    UnknownVariant { enum_name: SmolStr, variant_name: SmolStr },
    #[error("`{0}` is not an enum, so it has no variants")]
    NotAnEnum(SmolStr),
    #[error("`{0}` is a primitive type and has no constructor")]
    NotConstructible(SmolStr),
    #[error("Enum `{0}` has no constructor of its own; write one of its variants, such as `{0}::Variant`")]
    EnumNeedsVariant(SmolStr),
    #[error("Wrong number of arguments for `{callee}`: expected {expected}, found {found}")]
    ArgumentCount {
        callee: SmolStr,
        expected: usize,
        found: usize,
    },
    #[error("Expected type `{expected}`, found `{found}`")]
    TypeMismatch { expected: SmolStr, found: SmolStr },
    #[error("Type `{0}` is not a struct, so it has no fields")]
    NotAStruct(SmolStr),
    #[error("Struct `{struct_name}` has no field `{field_name}`")]
    UnknownField {
        struct_name: SmolStr,
        field_name: FieldName,
    },
    #[error("Built-in function `{builtin}` needs {requirement}, found {found}")]
    InvalidOperands {
        builtin: Builtin,
        requirement: &'static str,
        found: String,
    },
    #[error("The first argument of `{higher_order}` must be the name of a function")]
    FunctionNameExpected { higher_order: HigherOrder },
    #[error("Function `{function}` cannot be used here: {reason}")]
    InvalidFunctionArgument { function: FunctionName, reason: String },
    #[error("A `match` needs at least one arm")]
    NoMatchArms,
    #[error("The `match` does not cover every case, for example {witness}")]
    NonExhaustiveMatch { witness: String },
    #[error("Recursion is not supported, but functions call each other in a cycle: {cycle}")]
    CallCycle { cycle: String },
}

#[cfg(test)]
mod tests {
    use super::{CheckError, CheckErrorKind};
    use carbide_parser::{SourcePosition, Span};

    #[test]
    fn test_error_display_includes_location() {
        let span: Span = Span::new(SourcePosition::new(4, 9), SourcePosition::new(4, 12));
        let error: CheckError = CheckError::new(CheckErrorKind::NoMatchArms, span);
        assert_eq!(error.to_string(), "4:9: A `match` needs at least one arm");
        assert_eq!(error.kind(), &CheckErrorKind::NoMatchArms);
        assert_eq!(error.span(), span);
    }
}

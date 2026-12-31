use carbide_ast::{Callee, VariableName};
use carbide_parser::{ConstructorName, QualifiedVariant};
use carbide_types::{
    Arity, EnumName, FieldName, FunctionName, Span, SpecialForm, StructName, TypeConstructor, TypeName, TypeSpelling,
    VariantIndex, VariantName,
};
use std::fmt::{Display, Formatter, Result as FmtResult};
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
    pub const fn kind(&self) -> &CheckErrorKind {
        &self.kind
    }

    #[must_use]
    pub const fn span(&self) -> Span {
        self.span
    }
}

/// What is given a number of arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArgumentRecipient {
    Call(Callee),
    Constructor(ConstructorName),
}

/// The name, as source text writes it.
impl Display for ArgumentRecipient {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::Call(callee) => callee.fmt(formatter),
            Self::Constructor(name) => name.fmt(formatter),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CheckErrorKind {
    #[error("Type `{0}` is already defined")]
    DuplicateType(TypeName),
    #[error("Type `{0}` is not defined at this point")]
    UnknownType(TypeName),
    #[error("Struct `{struct_name}` has the field `{field_name}` more than once")]
    DuplicateField {
        struct_name: StructName,
        field_name: FieldName,
    },
    #[error("Enum `{0}` has no variants")]
    NoVariants(EnumName),
    #[error("Enum `{enum_name}` has the variant `{variant_name}` more than once")]
    DuplicateVariant {
        enum_name: EnumName,
        variant_name: VariantName,
    },
    #[error("Enum `{0}` has more than {limit} variants", limit = VariantIndex::COUNT)]
    TooManyVariants(EnumName),
    #[error("Function `{0}` is already defined")]
    DuplicateFunction(FunctionName),
    #[error("`{0}` is a built-in function and cannot be defined again")]
    BuiltinRedefinition(FunctionName),
    #[error("`{0}` is a built-in type and cannot be defined again")]
    BuiltinTypeRedefinition(TypeConstructor),
    #[error("Type `{0}` takes no type arguments")]
    NotATypeConstructor(TypeName),
    #[error("Wrong number of type arguments for `{type_constructor}`: expected {expected}, found {found}")]
    TypeArgumentCount {
        type_constructor: TypeConstructor,
        expected: Arity,
        found: Arity,
    },
    #[error("Function `{function_name}` has the parameter `{parameter_name}` more than once")]
    DuplicateParameter {
        function_name: FunctionName,
        parameter_name: VariableName,
    },
    #[error("Variable `{0}` is not defined")]
    UnknownVariable(VariableName),
    #[error("Variable `{0}` is already defined, and a name cannot be defined twice at once")]
    VariableAlreadyDefined(VariableName),
    #[error("Function `{0}` is not defined at this point")]
    UnknownFunction(FunctionName),
    #[error("Constructor `{0}` is not defined at this point")]
    UnknownConstructor(TypeName),
    #[error("Enum `{enum_name}` has no variant `{variant_name}`")]
    UnknownVariant {
        enum_name: EnumName,
        variant_name: VariantName,
    },
    #[error("`{0}` is not an enum, so it has no variants")]
    NotAnEnum(TypeName),
    #[error("`{0}` is a primitive type and has no constructor")]
    NotConstructible(TypeName),
    #[error(
        "Enum `{}` has no constructor of its own; write one of its variants, such as `{example}`",
        .example.enum_name()
    )]
    EnumNeedsVariant { example: QualifiedVariant },
    #[error("Wrong number of arguments for `{recipient}`: expected {expected}, found {found}")]
    ArgumentCount {
        recipient: ArgumentRecipient,
        expected: Arity,
        found: Arity,
    },
    #[error("Wrong number of sub-patterns for `{constructor}`: expected {expected}, found {found}")]
    SubPatternCount {
        constructor: ConstructorName,
        expected: Arity,
        found: Arity,
    },
    #[error("Expected type `{expected}`, found `{found}`")]
    TypeMismatch {
        expected: TypeSpelling,
        found: TypeSpelling,
    },
    #[error("Type `{0}` is not a struct, so it has no fields")]
    NotAStruct(TypeSpelling),
    #[error("Struct `{struct_name}` has no field `{field_name}`")]
    UnknownField {
        struct_name: StructName,
        field_name: FieldName,
    },
    #[error("Built-in function `{function}` needs {requirement}, found {}", CheckErrorKind::quoted_list(.found))]
    InvalidOperands {
        function: Callee,
        requirement: &'static str,
        found: Vec<TypeSpelling>,
    },
    #[error("`(empty Type)` needs a `List`, `Map`, or `Set` type, found `{0}`")]
    NotACollectionType(TypeSpelling),
    #[error("`{constructor}` matches an `Option`, but the value has type `{found}`")]
    NotAnOption {
        constructor: ConstructorName,
        found: TypeSpelling,
    },
    #[error("`{form}` needs {requirement}, found `{found}`")]
    NotIterable {
        form: SpecialForm,
        requirement: &'static str,
        found: TypeSpelling,
    },
    #[error("`{0}` cannot be given to `List::map` or to a `fold`")]
    NotApplicable(FunctionName),
    #[error("A `match` needs at least one arm")]
    NoMatchArms,
    #[error("This `match` arm is unreachable, because the arms before it match every value that it matches")]
    UnreachableArm,
    #[error("The `match` does not cover every case, for example `{witness}`")]
    NonExhaustiveMatch { witness: String },
    #[error("Function `{0}` calls itself, but recursion is not supported")]
    Recursion(FunctionName),
    #[error("The function body needs more nodes than the limit allows")]
    TooManyNodes,
}

impl CheckErrorKind {
    /// This kind of error, found at `span`.
    pub(crate) const fn at(self, span: Span) -> CheckError {
        CheckError { kind: self, span }
    }

    /// The names in a list such as "`Int32`, `Bool`".
    fn quoted_list(types: &[TypeSpelling]) -> String {
        let quoted: Vec<String> = types
            .iter()
            .map(|spelling: &TypeSpelling| format!("`{spelling}`"))
            .collect();
        quoted.join(", ")
    }

    /// Fails unless `found` arguments are given where the recipient takes `expected`.
    pub(crate) fn require_argument_count(
        recipient: impl FnOnce() -> ArgumentRecipient,
        expected: Arity,
        found: Arity,
    ) -> Result<(), Self> {
        if expected == found {
            Ok(())
        } else {
            Err(Self::ArgumentCount {
                recipient: recipient(),
                expected,
                found,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ArgumentRecipient, CheckError, CheckErrorKind};
    use crate::checker::Checker;
    use carbide_ast::Callee;
    use carbide_parser::DefinitionTree;
    use carbide_types::{Arity, FunctionName, SourcePosition};

    #[test]
    fn test_error_has_a_kind_and_a_location() {
        let tree: DefinitionTree = DefinitionTree::parse("(function f () Int32\n  x)").unwrap();
        let error: CheckError = Checker::check(&tree).err().unwrap();
        assert!(matches!(error.kind(), CheckErrorKind::UnknownVariable(_)));
        assert_eq!((error.span().start().line(), error.span().start().column()), (2, 3));
        assert_ne!(error.span().start(), SourcePosition::START);
        assert_eq!(error.to_string(), "2:3: Variable `x` is not defined");
    }

    #[test]
    fn test_argument_count() {
        let recipient: fn() -> ArgumentRecipient =
            || ArgumentRecipient::Call(Callee::Function(FunctionName::new("f").unwrap()));
        assert_eq!(
            CheckErrorKind::require_argument_count(recipient, Arity::TWO, Arity::TWO),
            Ok(())
        );
        let error: CheckErrorKind =
            CheckErrorKind::require_argument_count(recipient, Arity::TWO, Arity::NONE).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Wrong number of arguments for `f`: expected 2, found 0"
        );
    }
}

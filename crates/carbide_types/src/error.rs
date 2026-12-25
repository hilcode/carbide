use crate::name::{EnumName, FieldName, StructName, TypeName, VariantName};
use smol_str::SmolStr;
use thiserror::Error;

/// Why a text is not a valid name.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum NameError {
    #[error("A name cannot be empty")]
    Empty,
    #[error("`{0}` is a number, not a name")]
    Number(SmolStr),
    #[error("`{0}` is a literal, not a name")]
    BoolLiteral(SmolStr),
    #[error("Name `{name}` contains the invalid character {character:?}")]
    InvalidCharacter { name: SmolStr, character: char },
    #[error("Name `{0}` must start with an uppercase letter")]
    NotCapitalized(SmolStr),
    #[error("Name `{0}` must not start with an uppercase letter")]
    Capitalized(SmolStr),
    #[error("Name `{0}` is reserved")]
    Reserved(SmolStr),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TypeError {
    #[error("Type name `{0}` is already registered")]
    TypeNameAlreadyRegistered(TypeName),
    #[error("Struct `{struct_name}` has more than one field named `{field_name}`")]
    DuplicateFieldName {
        struct_name: StructName,
        field_name: FieldName,
    },
    #[error("Enum `{0}` has no variants")]
    NoVariants(EnumName),
    #[error("Enum `{enum_name}` has more than one variant named `{variant_name}`")]
    DuplicateVariantName {
        enum_name: EnumName,
        variant_name: VariantName,
    },
}

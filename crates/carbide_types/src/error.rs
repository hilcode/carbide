use crate::collection::TypeConstructor;
use crate::name::TypeName;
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
    Literal(SmolStr),
    #[error("Name `{name}` contains the invalid character {character:?}")]
    InvalidCharacter { name: SmolStr, character: char },
    #[error("Name `{0}` must start with an uppercase letter")]
    NotCapitalized(SmolStr),
    #[error("Name `{0}` must not start with an uppercase letter")]
    Capitalized(SmolStr),
    #[error("Name `{0}` is reserved")]
    Reserved(SmolStr),
    #[error("`{0}` is not a built-in function")]
    UnknownBuiltin(SmolStr),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TypeError {
    #[error("Type name `{0}` is already registered")]
    TypeNameAlreadyRegistered(TypeName),
    #[error("`{0}` is a built-in type and cannot be defined again")]
    BuiltinTypeName(TypeConstructor),
}

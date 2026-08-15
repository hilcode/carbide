use crate::name::TypeName;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TypeError {
    #[error("Type name '{0}' is already registered")]
    TypeNameAlreadyRegistered(TypeName),
}

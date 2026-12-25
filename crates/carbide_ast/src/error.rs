use carbide_tree::TreeError;
use carbide_types::TypeId;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AstError {
    #[error(transparent)]
    Tree(#[from] TreeError),

    #[error("Subtree replacement type mismatch: expected type identifier '{expected:?}', found '{found:?}'")]
    TypeMismatch { expected: TypeId, found: TypeId },
}

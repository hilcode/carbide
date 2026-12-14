use crate::depth::Depth;
use crate::node_position::NodePosition;
use carbide_types::TypeId;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AstError {
    #[error(
        "The node at position '{position:?}' has more children than there are nodes before it that have no parent"
    )]
    MissingChildren { position: NodePosition },

    #[error("The node at position '{root:?}' has no parent and is not the root")]
    UnattachedSubtree { root: NodePosition },

    #[error("A node would be deeper than the maximum depth of {maximum:?}")]
    DepthLimitExceeded { maximum: Depth },

    #[error("The node at position '{position:?}' is not a literal")]
    NotALiteral { position: NodePosition },

    #[error("A rewrite would hold more nodes than its limit allows, or than can be numbered")]
    TooManyNodes,

    #[error("The AST buffer has no nodes")]
    EmptyAstBuffer,

    #[error("The node belongs to another AST buffer")]
    ForeignNode,

    #[error("Subtree replacement type mismatch: expected type identifier '{expected:?}', found '{found:?}'")]
    TypeMismatch { expected: TypeId, found: TypeId },
}

use crate::table::NodePosition;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TreeError {
    #[error("The node at position {position:?} has more children than there are nodes before it that have no parent")]
    MissingChildren { position: NodePosition },

    #[error("The node at position {root:?} has no parent and is not the root")]
    UnattachedSubtree { root: NodePosition },

    #[error("The tree has no nodes")]
    EmptyTree,

    #[error("The node belongs to another tree")]
    ForeignNode,

    #[error("The tree would hold more nodes than its limit allows")]
    TooManyNodes,
}

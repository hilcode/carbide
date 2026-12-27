use crate::kind::NodeKind;
use crate::node::AstNode;
use carbide_tree::{NodePosition, TreeNode};
use carbide_types::TypeId;

/// A node of one buffer. It borrows the buffer, so it cannot outlive it, and another buffer refuses it.
#[derive(Debug, Clone, Copy)]
pub struct NodeRef<'buffer>(TreeNode<'buffer, AstNode>);

impl<'buffer> NodeRef<'buffer> {
    #[must_use]
    pub(crate) const fn new(node: TreeNode<'buffer, AstNode>) -> Self {
        Self(node)
    }

    #[must_use]
    pub(crate) const fn into_tree_node(self) -> TreeNode<'buffer, AstNode> {
        self.0
    }

    /// Where this node is among the nodes of its buffer.
    #[must_use]
    pub const fn position(self) -> NodePosition {
        self.0.position()
    }

    #[must_use]
    pub fn type_id(self) -> TypeId {
        self.0.item().type_id()
    }

    #[must_use]
    pub fn kind(self) -> &'buffer NodeKind {
        self.0.item().kind()
    }

    /// The children in order.
    pub fn children(self) -> impl Iterator<Item = NodeRef<'buffer>> {
        self.0.children().map(Self::new)
    }
}

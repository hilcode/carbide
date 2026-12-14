use crate::buffer::AstBuffer;
use crate::child_count::ChildCount;
use crate::kind::NodeKind;
use crate::node::AstNode;
use crate::node_position::{NodePosition, NodeRange};
use carbide_types::TypeId;
use smallvec::SmallVec;

/// A node of one buffer. It borrows the buffer, so it cannot outlive it and cannot be taken for a node of
/// another buffer.
#[derive(Debug, Clone, Copy)]
pub struct NodeRef<'buffer> {
    buffer: &'buffer AstBuffer,
    position: NodePosition,
}

/// Two references are equal if they are the same node of the same buffer.
impl PartialEq for NodeRef<'_> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.buffer, other.buffer) && self.position == other.position
    }
}

impl Eq for NodeRef<'_> {}

impl<'buffer> NodeRef<'buffer> {
    pub(crate) fn new(buffer: &'buffer AstBuffer, position: NodePosition) -> Self {
        Self { buffer, position }
    }

    fn node(self) -> &'buffer AstNode {
        self.buffer.node_at(self.position)
    }

    #[must_use]
    pub fn type_id(self) -> TypeId {
        self.node().type_id()
    }

    #[must_use]
    pub fn kind(self) -> &'buffer NodeKind {
        self.node().kind()
    }

    /// The children in order. They are found by walking back from this node: its last child is the node just
    /// before it, and each earlier child is the node just before the subtree of the child after it.
    pub fn children(self) -> impl Iterator<Item = NodeRef<'buffer>> {
        let mut children: SmallVec<[NodeRef<'buffer>; 4]> = SmallVec::new();
        let mut next_root: Option<NodePosition> = self.position.before();
        let mut remaining: ChildCount = self.node().child_count();
        while let Some(fewer) = remaining.without_one_child() {
            let child: NodeRef<'buffer> = NodeRef::new(self.buffer, next_root.expect("children precede their parent"));
            next_root = child.position.before_subtree(child.node().subtree_size());
            children.push(child);
            remaining = fewer;
        }
        children.into_iter().rev()
    }

    pub(crate) fn position(self) -> NodePosition {
        self.position
    }

    pub(crate) fn belongs_to(self, buffer: &AstBuffer) -> bool {
        std::ptr::eq(self.buffer, buffer)
    }

    pub(crate) fn subtree_range(self) -> NodeRange {
        self.position.subtree_range(self.node().subtree_size())
    }
}

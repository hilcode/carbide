use crate::buffer::{AstBuffer, AstBuilder};
use crate::child_count::ChildCount;
use crate::error::AstError;
use crate::kind::NodeKind;
use crate::literal::LiteralValue;
use crate::node::NodeSpec;
use crate::node_limit::NodeLimit;
use carbide_types::TypeId;
use smallvec::SmallVec;

/// Identifies a node of a `RewriteArena`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ArenaNodeId(u32);

impl ArenaNodeId {
    fn from_index(index: usize) -> Self {
        Self(u32::try_from(index).expect("an arena holds fewer than 2^32 nodes"))
    }

    fn index(self) -> usize {
        self.0 as usize
    }
}

/// A node of a `RewriteArena`. Unlike the nodes of an `AstBuffer`, the children are named, so that several nodes can
/// share a child.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ArenaNode {
    type_id: TypeId,
    kind: NodeKind,
    children: SmallVec<[ArenaNodeId; 2]>,
}

impl ArenaNode {
    pub(crate) fn new(type_id: TypeId, kind: NodeKind, children: SmallVec<[ArenaNodeId; 2]>) -> Self {
        Self {
            type_id,
            kind,
            children,
        }
    }

    pub(crate) fn literal(literal_value: LiteralValue) -> Self {
        Self::new(
            literal_value.type_id(),
            NodeKind::Literal(literal_value),
            SmallVec::new(),
        )
    }

    pub(crate) fn type_id(&self) -> TypeId {
        self.type_id
    }

    pub(crate) fn kind(&self) -> &NodeKind {
        &self.kind
    }

    pub(crate) fn children(&self) -> &[ArenaNodeId] {
        &self.children
    }
}

/// The nodes that one simplification pass builds. Nodes are only ever added, never changed, so a node can safely be
/// the child of several parents, and the nodes that a rewrite replaced stay behind unreferenced until the pass ends.
/// An arena holds at most as many nodes as its `NodeLimit` allows.
#[derive(Debug)]
pub(crate) struct RewriteArena {
    nodes: Vec<ArenaNode>,
    node_limit: NodeLimit,
}

impl RewriteArena {
    pub(crate) fn with_node_limit(node_limit: NodeLimit) -> Self {
        Self {
            nodes: Vec::new(),
            node_limit,
        }
    }

    pub(crate) fn push(&mut self, node: ArenaNode) -> Result<ArenaNodeId, AstError> {
        let node_count: u32 = u32::try_from(self.nodes.len()).map_err(|_| AstError::TooManyNodes)?;
        if !self.node_limit.allows_another_after(node_count) {
            return Err(AstError::TooManyNodes);
        }
        let node_id: ArenaNodeId = self.next_id();
        self.nodes.push(node);
        Ok(node_id)
    }

    /// The identifier of the node that the next `push` adds.
    pub(crate) fn next_id(&self) -> ArenaNodeId {
        ArenaNodeId::from_index(self.nodes.len())
    }

    pub(crate) fn node(&self, node_id: ArenaNodeId) -> &ArenaNode {
        &self.nodes[node_id.index()]
    }

    pub(crate) fn literal(&self, node_id: ArenaNodeId) -> Option<&LiteralValue> {
        match self.node(node_id).kind() {
            NodeKind::Literal(literal_value) => Some(literal_value),
            _ => None,
        }
    }

    /// Whether the subtrees below `left` and `right` are the same expression. Floats are the same when they are equal
    /// as numbers, so `0.0` and `-0.0` are.
    pub(crate) fn subtrees_equal(&self, left: ArenaNodeId, right: ArenaNodeId) -> bool {
        if left == right {
            return true;
        }
        let (left_node, right_node): (&ArenaNode, &ArenaNode) = (self.node(left), self.node(right));
        left_node.type_id() == right_node.type_id()
            && left_node.kind() == right_node.kind()
            && left_node.children().len() == right_node.children().len()
            && left_node.children().iter().zip(right_node.children()).all(
                |(&left_child, &right_child): (&ArenaNodeId, &ArenaNodeId)| {
                    self.subtrees_equal(left_child, right_child)
                },
            )
    }

    /// The tree below `root` as a buffer. A node that several parents share is copied for each of them, and the
    /// nodes that were left behind are dropped.
    pub(crate) fn into_buffer(self, root: ArenaNodeId) -> Result<AstBuffer, AstError> {
        let mut builder: AstBuilder = AstBuilder::new();
        self.copy_into(&mut builder, root);
        builder.finish()
    }

    fn copy_into(&self, builder: &mut AstBuilder, node_id: ArenaNodeId) {
        let node: &ArenaNode = self.node(node_id);
        for &child_id in node.children() {
            self.copy_into(builder, child_id);
        }
        builder.push(NodeSpec::new(
            node.type_id(),
            node.kind().clone(),
            ChildCount::of_len(node.children().len()),
        ));
    }
}

use crate::node::AstNode;
use std::ops::Index;

/// How many nodes a subtree holds, its root included. It lives with `NodePosition` because a subtree is a run of
/// consecutive positions, and the arithmetic between the two needs both raw values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubtreeSize(u32);

impl SubtreeSize {
    pub const LEAF: Self = Self(1);

    #[must_use]
    pub(crate) const fn plus(self, other: Self) -> Self {
        Self(self.0 + other.0)
    }
}

/// Where a node sits in its buffer. Only a buffer hands them out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodePosition(u32);

impl NodePosition {
    #[cfg(test)]
    pub(crate) const fn new(index: u32) -> Self {
        Self(index)
    }

    /// The position just before this one.
    #[must_use]
    pub(crate) const fn before(self) -> Option<Self> {
        match self.0.checked_sub(1) {
            Some(earlier) => Some(Self(earlier)),
            None => None,
        }
    }

    /// The position just before the subtree of `size` nodes that ends at this position.
    #[must_use]
    pub(crate) const fn before_subtree(self, size: SubtreeSize) -> Option<Self> {
        match self.0.checked_sub(size.0) {
            Some(earlier) => Some(Self(earlier)),
            None => None,
        }
    }

    /// The nodes of the subtree of `size` nodes that ends at this position.
    #[must_use]
    pub(crate) const fn subtree_range(self, size: SubtreeSize) -> NodeRange {
        NodeRange {
            start: Self(self.0 + 1 - size.0),
            last: self,
        }
    }
}

/// A run of consecutive positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NodeRange {
    start: NodePosition,
    last: NodePosition,
}

/// The nodes of a buffer, indexed by `NodePosition`. It is the only thing that turns positions into
/// indexes and slice bounds, and the only thing that turns a number of nodes into a position.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct NodeTable {
    nodes: Vec<AstNode>,
}

impl NodeTable {
    pub(crate) fn len(&self) -> u32 {
        u32::try_from(self.nodes.len()).expect("an AST holds fewer than 2^32 nodes")
    }

    /// The position that the next pushed node gets.
    pub(crate) fn next_position(&self) -> NodePosition {
        NodePosition(self.len())
    }

    pub(crate) fn push(&mut self, node: AstNode) {
        self.nodes.push(node);
    }

    pub(crate) fn positions(&self) -> impl ExactSizeIterator<Item = NodePosition> {
        (0..self.len()).map(NodePosition)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &AstNode> {
        self.nodes.iter()
    }

    /// Splits the nodes into those before `range`, in it, and after it.
    pub(crate) fn split_around(&self, range: NodeRange) -> (&[AstNode], &[AstNode], &[AstNode]) {
        let (before, from_start): (&[AstNode], &[AstNode]) = self.nodes.split_at(range.start.0 as usize);
        let (within, after): (&[AstNode], &[AstNode]) =
            from_start.split_at((range.last.0 - range.start.0 + 1) as usize);
        (before, within, after)
    }
}

impl Index<NodePosition> for NodeTable {
    type Output = AstNode;

    fn index(&self, position: NodePosition) -> &AstNode {
        &self.nodes[position.0 as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_positions_around_a_subtree() {
        let three: SubtreeSize = SubtreeSize::LEAF.plus(SubtreeSize::LEAF).plus(SubtreeSize::LEAF);
        let last: NodePosition = NodePosition::new(5);
        assert_eq!(last.before(), Some(NodePosition::new(4)));
        assert_eq!(last.before_subtree(three), Some(NodePosition::new(2)));
        assert_eq!(NodePosition::new(2).before_subtree(three), None);
        assert_eq!(NodePosition::new(0).before(), None);
        let range: NodeRange = last.subtree_range(three);
        assert_eq!(range.start, NodePosition::new(3));
        assert_eq!(range.last, last);
    }
}

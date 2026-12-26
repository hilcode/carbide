use crate::error::TreeError;
use crate::forest::Forest;
use crate::table::ChildCount;
use crate::table::Entry;
use crate::table::NodeLimit;
use crate::table::NodePosition;
use crate::table::NodeTable;
use crate::table::SubtreeSize;
use crate::tree::Tree;

/// The root of a subtree that has no parent yet.
#[derive(Debug, Clone, Copy)]
struct OpenSubtree {
    root: NodePosition,
    size: SubtreeSize,
}

/// Builds a forest from nodes given in post-order: every node comes after its children. This is the one place that
/// establishes that a sequence of nodes is a forest that is not too large, and, in `finish_tree`, that it is exactly
/// one tree.
#[derive(Debug)]
pub struct TreeBuilder<Item> {
    nodes: NodeTable<Item>,
    /// The subtrees that have no parent yet, in the order of their roots.
    open_subtrees: Vec<OpenSubtree>,
    limit: NodeLimit,
}

impl<Item> TreeBuilder<Item> {
    #[must_use]
    pub fn new(limit: NodeLimit) -> Self {
        Self {
            nodes: NodeTable::default(),
            open_subtrees: Vec::new(),
            limit,
        }
    }

    /// Adds a node whose children are the last `child_count` nodes that have no parent yet.
    ///
    /// # Errors
    ///
    /// If there are fewer of those or if the limit does not allow another node. Nothing is added then.
    pub fn push(&mut self, item: Item, child_count: ChildCount) -> Result<(), TreeError> {
        if !self.limit.allows_another_after(self.nodes.entry_count()) {
            return Err(TreeError::TooManyNodes);
        }
        let position: NodePosition = self.nodes.next_position();
        let first_child: usize = child_count
            .first_child_among(self.open_subtrees.len())
            .ok_or(TreeError::MissingChildren { position })?;
        let size: SubtreeSize = self
            .open_subtrees
            .drain(first_child..)
            .fold(SubtreeSize::LEAF, |size: SubtreeSize, child: OpenSubtree| {
                size.plus(child.size)
            });
        self.open_subtrees.push(OpenSubtree { root: position, size });
        self.nodes.push(Entry::new(item, child_count, size));
        Ok(())
    }

    #[must_use]
    pub fn finish_forest(self) -> Forest<Item> {
        Forest::new(self.nodes, self.limit)
    }

    /// The tree that the nodes form.
    ///
    /// # Errors
    ///
    /// Unless the nodes form exactly one tree.
    pub fn finish_tree(self) -> Result<Tree<Item>, TreeError> {
        match self.open_subtrees.as_slice() {
            [] => Err(TreeError::EmptyTree),
            [_root] => Ok(Tree::new(self.finish_forest())),
            [unattached, ..] => Err(TreeError::UnattachedSubtree { root: unattached.root }),
        }
    }
}

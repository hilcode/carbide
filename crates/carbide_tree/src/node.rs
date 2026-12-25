use crate::table::ChildCount;
use crate::table::Entry;
use crate::table::NodePosition;
use crate::table::NodeRange;
use crate::tree::Tree;
use smallvec::SmallVec;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use std::ptr::eq;

/// A node of a tree, together with the tree it is in. It borrows its tree, so it cannot outlive it, and another
/// tree refuses it.
pub struct TreeNode<'tree, Item> {
    tree: &'tree Tree<Item>,
    position: NodePosition,
}

/// Shows the node, not the whole tree that it borrows.
impl<Item: Debug> Debug for TreeNode<'_, Item> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter
            .debug_struct("TreeNode")
            .field("position", &self.position)
            .field("item", self.item())
            .finish()
    }
}

impl<Item> Clone for TreeNode<'_, Item> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<Item> Copy for TreeNode<'_, Item> {}

impl<'tree, Item> TreeNode<'tree, Item> {
    #[must_use]
    pub(crate) const fn new(tree: &'tree Tree<Item>, position: NodePosition) -> Self {
        Self { tree, position }
    }

    #[must_use]
    fn entry(self) -> &'tree Entry<Item> {
        &self.tree.table()[self.position]
    }

    #[must_use]
    pub fn item(self) -> &'tree Item {
        self.entry().item()
    }

    /// The children in order.
    pub fn children(self) -> impl DoubleEndedIterator<Item = TreeNode<'tree, Item>> + ExactSizeIterator {
        // The walk finds the last child first.
        let mut children: SmallVec<[TreeNode<'tree, Item>; 4]> = SmallVec::new();
        let mut next_child: Option<NodePosition> = self.position.before();
        let mut remaining: ChildCount = self.entry().child_count();
        while let Some(fewer) = remaining.without_one_child() {
            let child: TreeNode<'tree, Item> = Self::new(self.tree, next_child.expect("children precede their parent"));
            next_child = child.position.before_subtree(child.entry().subtree_size());
            children.push(child);
            remaining = fewer;
        }
        children.into_iter().rev()
    }

    #[must_use]
    pub(crate) fn belongs_to(self, tree: &Tree<Item>) -> bool {
        eq(self.tree, tree)
    }

    #[must_use]
    pub(crate) fn subtree_range(self) -> NodeRange {
        self.position.subtree_range(self.entry().subtree_size())
    }
}

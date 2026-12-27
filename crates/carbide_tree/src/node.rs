use crate::forest::Forest;
use crate::table::ChildCount;
use crate::table::Entry;
use crate::table::NodeLimit;
use crate::table::NodePosition;
use crate::table::NodeRange;
use smallvec::SmallVec;
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;
use std::ptr::eq;

/// A node of a tree or forest, together with the one it is in. It borrows its forest, so it cannot outlive it, and
/// another tree refuses it.
pub struct TreeNode<'forest, Item> {
    forest: &'forest Forest<Item>,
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

impl<'forest, Item> TreeNode<'forest, Item> {
    #[must_use]
    pub(crate) const fn new(forest: &'forest Forest<Item>, position: NodePosition) -> Self {
        Self { forest, position }
    }

    #[must_use]
    fn entry(self) -> &'forest Entry<Item> {
        &self.forest.nodes()[self.position]
    }

    #[must_use]
    pub fn item(self) -> &'forest Item {
        self.entry().item()
    }

    #[must_use]
    pub const fn position(self) -> NodePosition {
        self.position
    }

    #[must_use]
    pub fn is_leaf(self) -> bool {
        self.entry().child_count().is_zero()
    }

    /// The limit of the forest that this node is in.
    #[must_use]
    pub const fn limit(self) -> NodeLimit {
        self.forest.limit()
    }

    /// The children in order.
    pub fn children(self) -> impl DoubleEndedIterator<Item = TreeNode<'forest, Item>> + ExactSizeIterator {
        // The walk finds the last child first.
        let mut children: SmallVec<[TreeNode<'forest, Item>; 4]> = SmallVec::new();
        let mut next_child: Option<NodePosition> = self.position.before();
        let mut remaining: ChildCount = self.entry().child_count();
        while let Some(fewer) = remaining.without_one_child() {
            let child: TreeNode<'forest, Item> =
                Self::new(self.forest, next_child.expect("children precede their parent"));
            next_child = child.position.before_subtree(child.entry().subtree_size());
            children.push(child);
            remaining = fewer;
        }
        children.into_iter().rev()
    }

    #[must_use]
    pub(crate) fn belongs_to(self, forest: &Forest<Item>) -> bool {
        eq(self.forest, forest)
    }

    #[must_use]
    pub(crate) fn subtree_range(self) -> NodeRange {
        self.position.subtree_range(self.entry().subtree_size())
    }
}

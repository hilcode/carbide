use crate::error::TreeError;
use std::fmt::{Display, Formatter, Result as FmtResult};
use std::ops::Index;

/// How many children a node has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChildCount(u32);

impl ChildCount {
    pub const NONE: Self = Self(0);
    pub const ONE: Self = Self(1);
    pub const TWO: Self = Self(2);

    #[must_use]
    pub const fn new(count: u32) -> Self {
        Self(count)
    }

    /// The count of the parts of something that is known to have fewer than 2^32 of them.
    ///
    /// # Panics
    ///
    /// If `count` is 2^32 or more.
    #[must_use]
    pub fn of(count: usize) -> Self {
        Self::try_from(count).expect("there are fewer than 2^32 parts")
    }

    /// How many things there are once one is added to `count` for each child.
    #[must_use]
    pub const fn added_to(self, count: u32) -> u32 {
        count + self.0
    }

    /// How many of `count` things are left once one is taken for each child.
    ///
    /// # Panics
    ///
    /// If there are fewer than that.
    #[must_use]
    pub const fn taken_from(self, count: usize) -> usize {
        count
            .checked_sub(self.0 as usize)
            .expect("there are enough to take from")
    }

    /// The count with one child fewer, or `None` if there are no children. Loops that visit the children
    /// of a node repeat this until it runs out.
    #[must_use]
    pub(crate) const fn without_one_child(self) -> Option<Self> {
        match self.0.checked_sub(1) {
            Some(fewer) => Some(Self(fewer)),
            None => None,
        }
    }

    pub(crate) const fn is_zero(self) -> bool {
        self.0 == 0
    }

    /// Where the children of a node begin among `available` nodes that have no parent, or `None` if there are
    /// fewer than this many.
    #[must_use]
    pub(crate) const fn first_child_among(self, available: usize) -> Option<usize> {
        available.checked_sub(self.0 as usize)
    }
}

impl Display for ChildCount {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        self.0.fmt(formatter)
    }
}

impl TryFrom<usize> for ChildCount {
    type Error = TreeError;

    fn try_from(count: usize) -> Result<Self, TreeError> {
        u32::try_from(count).map(Self).map_err(|_| TreeError::TooManyNodes)
    }
}

/// How many nodes a subtree holds, its root included. It lives with `NodePosition` because a subtree is a run of
/// consecutive positions, and the arithmetic between the two needs both raw values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SubtreeSize(u32);

impl SubtreeSize {
    pub(crate) const LEAF: Self = Self(1);

    /// The sizes added up never exceed the number of nodes in the tree, which a `NodeLimit` keeps within `u32`.
    #[must_use]
    pub(crate) const fn plus(self, other: Self) -> Self {
        Self(self.0 + other.0)
    }
}

/// The most nodes that a tree or forest may hold. Because a subtree is part of its tree, this also bounds every
/// subtree size and every position, which are 32 bits wide.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeLimit(u32);

impl NodeLimit {
    /// What the node representation can hold at most, and the limit when none is chosen.
    pub const MAXIMUM: Self = Self(u32::MAX);

    #[must_use]
    pub const fn new(node_count: u32) -> Self {
        Self(node_count)
    }

    /// Whether something may hold `node_count` nodes.
    #[must_use]
    pub fn allows(self, node_count: usize) -> bool {
        u32::try_from(node_count).is_ok_and(|node_count: u32| node_count <= self.0)
    }

    /// Whether something that already holds `node_count` nodes may hold one more.
    #[must_use]
    pub fn allows_another_after(self, node_count: usize) -> bool {
        node_count
            .checked_add(1)
            .is_some_and(|extended_count: usize| self.allows(extended_count))
    }
}

impl Default for NodeLimit {
    fn default() -> Self {
        Self::MAXIMUM
    }
}

/// Where a node sits among the nodes of its tree, which are stored with children before their parents. Only a tree
/// hands them out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodePosition(u32);

impl NodePosition {
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub const fn at(index: u32) -> Self {
        Self(index)
    }

    /// The element of `elements` for the node at this position, if `elements` has something for each node, in the
    /// order of the nodes.
    #[must_use]
    pub fn select<Element>(self, elements: &[Element]) -> Option<&Element> {
        elements.get(self.0 as usize)
    }

    /// The position just before this one.
    #[must_use]
    pub(crate) const fn before(self) -> Option<Self> {
        self.before_subtree(SubtreeSize::LEAF)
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

/// A node as a table stores it: the item, how many children it has, and the size of the subtree that it is the
/// root of. The subtree is the run of that many nodes that ends at this node.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Entry<Item> {
    item: Item,
    child_count: ChildCount,
    subtree_size: SubtreeSize,
}

impl<Item> Entry<Item> {
    #[must_use]
    pub(crate) const fn new(item: Item, child_count: ChildCount, subtree_size: SubtreeSize) -> Self {
        Self {
            item,
            child_count,
            subtree_size,
        }
    }

    #[must_use]
    pub(crate) const fn item(&self) -> &Item {
        &self.item
    }

    #[must_use]
    pub(crate) const fn child_count(&self) -> ChildCount {
        self.child_count
    }

    #[must_use]
    pub(crate) const fn subtree_size(&self) -> SubtreeSize {
        self.subtree_size
    }
}

/// The nodes of a tree, indexed by `NodePosition`. It is the only thing that turns positions into indexes and
/// slice bounds, and the only thing that turns a number of nodes into a position.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NodeTable<Item> {
    entries: Vec<Entry<Item>>,
}

impl<Item> Default for NodeTable<Item> {
    fn default() -> Self {
        Self { entries: Vec::new() }
    }
}

impl<Item> NodeTable<Item> {
    #[must_use]
    pub(crate) const fn entry_count(&self) -> usize {
        self.entries.len()
    }

    /// The position that the next pushed node gets.
    #[must_use]
    pub(crate) fn next_position(&self) -> NodePosition {
        NodePosition(u32::try_from(self.entries.len()).expect("a node limit keeps a tree within 2^32 nodes"))
    }

    #[must_use]
    pub(crate) fn last_position(&self) -> Option<NodePosition> {
        self.next_position().before()
    }

    pub(crate) fn push(&mut self, entry: Entry<Item>) {
        self.entries.push(entry);
    }

    pub(crate) fn positions(&self) -> impl ExactSizeIterator<Item = NodePosition> {
        (0..self.next_position().0).map(NodePosition)
    }

    /// The entries of the subtree that fills `range`.
    #[must_use]
    pub(crate) fn within(&self, range: NodeRange) -> &[Entry<Item>] {
        &self.entries[range.start.0 as usize..=range.last.0 as usize]
    }

    /// The entries of this table, in order, with those in `range` replaced by all of those in `replacement`.
    pub(crate) fn replacing<'table>(
        &'table self,
        range: NodeRange,
        replacement: &'table Self,
    ) -> impl Iterator<Item = &'table Entry<Item>> {
        self.entries[..range.start.0 as usize]
            .iter()
            .chain(&replacement.entries)
            .chain(&self.entries[range.last.0 as usize + 1..])
    }
}

impl<Item> Index<NodePosition> for NodeTable<Item> {
    type Output = Entry<Item>;

    fn index(&self, position: NodePosition) -> &Entry<Item> {
        &self.entries[position.0 as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::ChildCount;
    use super::NodeLimit;
    use super::NodePosition;
    use super::NodeRange;
    use super::SubtreeSize;
    use crate::error::TreeError;

    #[test]
    fn test_without_one_child_counts_down_to_none() {
        assert_eq!(ChildCount::NONE.without_one_child(), None);
        assert_eq!(ChildCount::ONE.without_one_child(), Some(ChildCount::NONE));
        assert_eq!(ChildCount::new(3).without_one_child(), Some(ChildCount::TWO));
    }

    #[test]
    fn test_children_begin_among_the_nodes_without_a_parent() {
        assert_eq!(ChildCount::NONE.first_child_among(0), Some(0));
        assert_eq!(ChildCount::TWO.first_child_among(5), Some(3));
        assert_eq!(ChildCount::TWO.first_child_among(1), None);
    }

    #[test]
    fn test_child_count_from_a_length() {
        assert_eq!(ChildCount::try_from(3_usize), Ok(ChildCount::new(3)));
        assert_eq!(ChildCount::try_from(usize::MAX), Err(TreeError::TooManyNodes));
        assert_eq!(ChildCount::of(3), ChildCount::new(3));
        assert_eq!(ChildCount::of(3).to_string(), "3");
    }

    #[test]
    #[should_panic(expected = "there are fewer than 2^32 parts")]
    fn test_child_count_of_too_many_parts() {
        let _ = ChildCount::of(usize::MAX);
    }

    #[test]
    fn test_a_position_selects_the_element_of_its_node() {
        let elements: [char; 2] = ['a', 'b'];
        assert_eq!(NodePosition::at(1).select(&elements), Some(&'b'));
        assert_eq!(NodePosition::at(2).select(&elements), None);
    }

    #[test]
    fn test_positions_around_a_subtree() {
        let three: SubtreeSize = SubtreeSize::LEAF.plus(SubtreeSize::LEAF).plus(SubtreeSize::LEAF);
        let last: NodePosition = NodePosition(5);
        assert_eq!(last.before(), Some(NodePosition(4)));
        assert_eq!(last.before_subtree(three), Some(NodePosition(2)));
        assert_eq!(NodePosition(2).before_subtree(three), None);
        assert_eq!(NodePosition(0).before(), None);
        assert_eq!(
            last.subtree_range(three),
            NodeRange {
                start: NodePosition(3),
                last
            }
        );
    }

    #[test]
    fn test_limit_allows_nodes_until_it_is_reached() {
        let limit: NodeLimit = NodeLimit::new(2);
        assert!(limit.allows_another_after(0));
        assert!(limit.allows_another_after(1));
        assert!(!limit.allows_another_after(2));
        assert!(!NodeLimit::MAXIMUM.allows_another_after(usize::MAX));
        assert_eq!(NodeLimit::default(), NodeLimit::MAXIMUM);
    }
}

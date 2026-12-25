use crate::builder::TreeBuilder;
use crate::error::TreeError;
use crate::node::TreeNode;
use crate::table::Entry;
use crate::table::NodeLimit;
use crate::table::NodePosition;
use crate::table::NodeTable;

/// One tree: nodes in which every node but the last is the child of exactly one node, so the last is the root.
#[derive(Debug, Clone)]
pub struct Tree<Item> {
    nodes: NodeTable<Item>,
    /// Not part of what a tree is, so two trees with the same nodes are equal whatever their limits.
    limit: NodeLimit,
}

impl<Item: PartialEq> PartialEq for Tree<Item> {
    fn eq(&self, other: &Self) -> bool {
        self.nodes == other.nodes
    }
}

impl<Item> Tree<Item> {
    /// The nodes must form exactly one tree.
    #[must_use]
    pub(crate) const fn new(nodes: NodeTable<Item>, limit: NodeLimit) -> Self {
        Self { nodes, limit }
    }

    #[must_use]
    pub(crate) const fn table(&self) -> &NodeTable<Item> {
        &self.nodes
    }

    /// The limit that this tree was built to keep to, and that anything built from it keeps to as well.
    #[must_use]
    pub const fn limit(&self) -> NodeLimit {
        self.limit
    }

    #[must_use]
    pub fn root(&self) -> TreeNode<'_, Item> {
        let last_position: NodePosition = self.nodes.last_position().expect("a tree has a root");
        TreeNode::new(self, last_position)
    }

    /// Every node, children before their parents.
    pub fn nodes(&self) -> impl ExactSizeIterator<Item = TreeNode<'_, Item>> {
        self.nodes.positions().map(|position| TreeNode::new(self, position))
    }

    /// # Errors
    ///
    /// If `node` belongs to another tree.
    pub fn check_owns(&self, node: TreeNode<'_, Item>) -> Result<(), TreeError> {
        if node.belongs_to(self) {
            Ok(())
        } else {
            Err(TreeError::ForeignNode)
        }
    }
}

impl<Item: Clone> Tree<Item> {
    /// Copies the subtree below `subtree_root` into a tree of its own.
    ///
    /// # Errors
    ///
    /// If `subtree_root` belongs to another tree.
    pub fn subtree(&self, subtree_root: TreeNode<'_, Item>) -> Result<Self, TreeError> {
        self.check_owns(subtree_root)?;
        self.build_from(self.nodes.within(subtree_root.subtree_range()))
    }

    /// A copy of this tree in which the subtree below `target` is replaced by a copy of `replacement`. This tree,
    /// and every node reference into it, stays as it was.
    ///
    /// # Errors
    ///
    /// If `target` belongs to another tree, or if the result would exceed the limit of this tree.
    pub fn with_subtree_replaced(&self, target: TreeNode<'_, Item>, replacement: &Self) -> Result<Self, TreeError> {
        self.check_owns(target)?;
        self.build_from(self.nodes.replacing(target.subtree_range(), &replacement.nodes))
    }

    /// A tree of copies of `entries`, with the limit of this one.
    fn build_from<'entry>(&self, entries: impl IntoIterator<Item = &'entry Entry<Item>>) -> Result<Self, TreeError>
    where
        Item: 'entry,
    {
        let mut builder: TreeBuilder<Item> = TreeBuilder::new(self.limit);
        for entry in entries {
            builder.push(entry.item().clone(), entry.child_count())?;
        }
        builder.finish_tree()
    }
}

#[cfg(test)]
mod tests {
    use super::Tree;
    use crate::builder::TreeBuilder;
    use crate::error::TreeError;
    use crate::node::TreeNode;
    use crate::table::ChildCount;
    use crate::table::NodeLimit;
    use crate::table::NodePosition;

    impl Tree<&'static str> {
        fn build(limit: NodeLimit, nodes: &[(&'static str, u32)]) -> Result<Self, TreeError> {
            let mut builder: TreeBuilder<&str> = TreeBuilder::new(limit);
            for (name, child_count) in nodes {
                builder.push(name, ChildCount::new(*child_count))?;
            }
            builder.finish_tree()
        }

        fn of(nodes: &[(&'static str, u32)]) -> Self {
            Self::build(NodeLimit::MAXIMUM, nodes).unwrap()
        }

        /// `a` and `b` below `sum`, with `c` and `sum` below `product`.
        fn product_of_sum() -> Self {
            Self::of(&[("a", 0), ("b", 0), ("sum", 2), ("c", 0), ("product", 2)])
        }
    }

    impl<'tree, Item> TreeNode<'tree, Item> {
        fn child_list(self) -> Vec<TreeNode<'tree, Item>> {
            self.children().collect()
        }
    }

    struct ItemNames;

    impl ItemNames {
        fn of(nodes: &[TreeNode<'_, &'static str>]) -> Vec<&'static str> {
            nodes.iter().map(|node: &TreeNode<'_, &str>| *node.item()).collect()
        }
    }

    #[test]
    fn test_single_node() {
        let only: Tree<&str> = Tree::of(&[("only", 0)]);
        assert_eq!(*only.root().item(), "only");
        assert!(only.root().child_list().is_empty());
        assert_eq!(only.nodes().len(), 1);
    }

    #[test]
    #[expect(clippy::clone_on_copy, reason = "the `Clone` implementation itself is under test")]
    fn test_cloned_node_is_the_same_node() {
        let only: Tree<&str> = Tree::of(&[("only", 0)]);
        let root: TreeNode<'_, &str> = only.root();
        let cloned: TreeNode<'_, &str> = root.clone();
        assert_eq!(cloned.item(), root.item());
    }

    #[test]
    fn test_debug_output_of_a_node_leaves_out_the_rest_of_its_tree() {
        let product: Tree<&str> = Tree::product_of_sum();
        let sum: TreeNode<'_, &str> = product.root().child_list()[0];
        assert_eq!(
            format!("{sum:?}"),
            "TreeNode { position: NodePosition(2), item: \"sum\" }"
        );
    }

    #[test]
    fn test_children_come_in_order_at_every_level() {
        let product: Tree<&str> = Tree::product_of_sum();
        let children: Vec<TreeNode<'_, &str>> = product.root().child_list();
        assert_eq!(ItemNames::of(&children), ["sum", "c"]);
        assert_eq!(ItemNames::of(&children[0].child_list()), ["a", "b"]);
        assert!(children[1].child_list().is_empty());
        assert_eq!(
            ItemNames::of(&product.nodes().collect::<Vec<_>>()),
            ["a", "b", "sum", "c", "product"]
        );
    }

    #[test]
    fn test_very_deep_tree_is_handled_without_recursion() {
        const LEVELS: usize = 1_000_000;
        let mut builder: TreeBuilder<usize> = TreeBuilder::new(NodeLimit::MAXIMUM);
        builder.push(0, ChildCount::NONE).unwrap();
        for level in 1..LEVELS {
            builder.push(level, ChildCount::ONE).unwrap();
        }
        let deep: Tree<usize> = builder.finish_tree().unwrap();
        assert_eq!(*deep.root().item(), LEVELS - 1);
        assert_eq!(deep.root().child_list().len(), 1);
        assert_eq!(deep.clone(), deep);
        assert_eq!(deep.subtree(deep.root()).unwrap(), deep);
        let leaf: TreeNode<'_, usize> = deep.nodes().next().unwrap();
        assert_eq!(
            deep.with_subtree_replaced(leaf, &deep.subtree(leaf).unwrap()).unwrap(),
            deep
        );
    }

    #[test]
    fn test_builder_errors() {
        let missing: fn(u32) -> TreeError = |position: u32| TreeError::MissingChildren {
            position: NodePosition::new(position),
        };
        let unattached: fn(u32) -> TreeError = |root: u32| TreeError::UnattachedSubtree {
            root: NodePosition::new(root),
        };
        let cases: [(&[(&str, u32)], TreeError); 5] = [
            (&[], TreeError::EmptyTree),
            (&[("a", 0), ("sum", 2)], missing(1)),
            (&[("a", 0), ("b", 0), ("sum", 3)], missing(2)),
            (&[("a", 0), ("b", 0)], unattached(0)),
            (&[("a", 0), ("b", 0), ("c", 0), ("sum", 2)], unattached(0)),
        ];
        for (nodes, expected) in cases {
            assert_eq!(Tree::build(NodeLimit::MAXIMUM, nodes), Err(expected), "{nodes:?}");
        }
    }

    #[test]
    fn test_failed_push_adds_nothing() {
        let mut builder: TreeBuilder<&str> = TreeBuilder::new(NodeLimit::MAXIMUM);
        builder.push("a", ChildCount::NONE).unwrap();
        assert_eq!(
            builder.push("sum", ChildCount::TWO),
            Err(TreeError::MissingChildren {
                position: NodePosition::new(1)
            })
        );
        builder.push("wrap", ChildCount::ONE).unwrap();
        assert_eq!(ItemNames::of(&[builder.finish_tree().unwrap().root()]), ["wrap"]);
    }

    #[test]
    fn test_limit_counts_the_nodes_without_a_parent() {
        let mut builder: TreeBuilder<&str> = TreeBuilder::new(NodeLimit::new(3));
        for name in ["a", "b", "c"] {
            builder.push(name, ChildCount::NONE).unwrap();
        }
        assert_eq!(builder.push("d", ChildCount::NONE), Err(TreeError::TooManyNodes));
    }

    #[test]
    fn test_limit_bounds_a_subtree() {
        let limit: NodeLimit = NodeLimit::new(3);
        assert!(Tree::build(limit, &[("a", 0), ("b", 0), ("sum", 2)]).is_ok());
        assert_eq!(
            Tree::build(limit, &[("a", 0), ("b", 0), ("sum", 2), ("wrap", 1)]),
            Err(TreeError::TooManyNodes)
        );
    }

    #[test]
    fn test_limit_is_kept_by_trees_made_from_a_tree() {
        let limited: Tree<&str> = Tree::build(
            NodeLimit::new(5),
            &[("a", 0), ("b", 0), ("sum", 2), ("c", 0), ("product", 2)],
        )
        .unwrap();
        assert_eq!(limited.limit(), NodeLimit::new(5));
        let sum: TreeNode<'_, &str> = limited.root().child_list()[0];
        assert_eq!(limited.subtree(sum).unwrap().limit(), NodeLimit::new(5));
        let replacement: Tree<&str> = Tree::of(&[("x", 0), ("y", 0), ("z", 0), ("sum", 3)]);
        assert_eq!(
            limited.with_subtree_replaced(sum, &replacement),
            Err(TreeError::TooManyNodes)
        );
        assert_eq!(
            limited
                .with_subtree_replaced(sum, &Tree::of(&[("x", 0)]))
                .unwrap()
                .nodes()
                .len(),
            3
        );
    }

    #[test]
    fn test_equal_trees_are_equal_whatever_their_limits() {
        let nodes: [(&str, u32); 2] = [("a", 0), ("wrap", 1)];
        assert_eq!(
            Tree::build(NodeLimit::new(2), &nodes),
            Tree::build(NodeLimit::MAXIMUM, &nodes)
        );
    }

    #[test]
    fn test_subtree() {
        let product: Tree<&str> = Tree::product_of_sum();
        let sum: TreeNode<'_, &str> = product.root().child_list()[0];
        assert_eq!(
            product.subtree(sum).unwrap(),
            Tree::of(&[("a", 0), ("b", 0), ("sum", 2)])
        );
        assert_eq!(product.subtree(sum.child_list()[1]).unwrap(), Tree::of(&[("b", 0)]));
    }

    #[test]
    fn test_replace_subtrees() {
        let product: Tree<&str> = Tree::product_of_sum();
        let sum: TreeNode<'_, &str> = product.root().child_list()[0];
        let shrunk: Tree<&str> = product.with_subtree_replaced(sum, &Tree::of(&[("x", 0)])).unwrap();
        assert_eq!(shrunk, Tree::of(&[("x", 0), ("c", 0), ("product", 2)]));
        let grown: Tree<&str> = product.with_subtree_replaced(sum.child_list()[0], &product).unwrap();
        assert_eq!(grown.nodes().len(), 9);
        assert_eq!(product.nodes().len(), 5);
        assert_eq!(product.with_subtree_replaced(product.root(), &shrunk).unwrap(), shrunk);
    }

    #[test]
    fn test_nodes_of_other_trees_are_rejected() {
        let product: Tree<&str> = Tree::product_of_sum();
        let other: Tree<&str> = Tree::product_of_sum();
        assert_eq!(product, other);
        assert_eq!(product.subtree(other.root()), Err(TreeError::ForeignNode));
        assert_eq!(
            product.with_subtree_replaced(other.root(), &product),
            Err(TreeError::ForeignNode)
        );
    }
}

use crate::node::TreeNode;
use crate::table::NodeLimit;
use crate::table::NodePosition;
use crate::table::NodeTable;

/// Any number of trees, one after the other.
#[derive(Debug, Clone)]
pub struct Forest<Item> {
    nodes: NodeTable<Item>,
    /// Not part of what a forest is, so two forests with the same trees are equal whatever their limits.
    limit: NodeLimit,
}

impl<Item: PartialEq> PartialEq for Forest<Item> {
    fn eq(&self, other: &Self) -> bool {
        self.nodes == other.nodes
    }
}

impl<Item> Forest<Item> {
    pub(crate) const fn new(nodes: NodeTable<Item>, limit: NodeLimit) -> Self {
        Self { nodes, limit }
    }

    pub(crate) const fn nodes(&self) -> &NodeTable<Item> {
        &self.nodes
    }

    /// The limit that this forest was built to keep to, and that anything built from it keeps to as well.
    #[must_use]
    pub const fn limit(&self) -> NodeLimit {
        self.limit
    }

    /// The root of each tree, in order.
    #[must_use]
    pub fn roots(&self) -> Vec<TreeNode<'_, Item>> {
        let mut roots: Vec<TreeNode<'_, Item>> = Vec::new();
        let mut next_root: Option<NodePosition> = self.nodes.last_position();
        while let Some(position) = next_root {
            let root: TreeNode<'_, Item> = TreeNode::new(self, position);
            next_root = position.before_subtree(self.nodes[position].subtree_size());
            roots.push(root);
        }
        roots.reverse();
        roots
    }
}

#[cfg(test)]
mod tests {
    use crate::builder::TreeBuilder;
    use crate::node::TreeNode;
    use crate::table::ChildCount;
    use crate::table::NodeLimit;

    #[test]
    fn test_forest_roots_in_order() {
        let mut builder: TreeBuilder<&str> = TreeBuilder::new(NodeLimit::MAXIMUM);
        for (name, child_count) in [
            ("a", 0),
            ("b", 0),
            ("pair", 2),
            ("single", 0),
            ("c", 0),
            ("d", 0),
            ("wrap", 1),
        ] {
            builder.push(name, ChildCount::new(child_count)).unwrap();
        }
        let roots: Vec<&str> = builder
            .finish_forest()
            .roots()
            .into_iter()
            .map(|root: TreeNode<'_, &str>| *root.item())
            .collect();
        assert_eq!(roots, ["pair", "single", "c", "wrap"]);
    }

    #[test]
    fn test_empty_forest_has_no_roots() {
        let empty: TreeBuilder<&str> = TreeBuilder::new(NodeLimit::MAXIMUM);
        assert!(empty.finish_forest().roots().is_empty());
    }
}

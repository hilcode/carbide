use crate::deferred::DeferredTreeBuilder;
use crate::error::AstError;
use crate::node::{AstNode, NodeSpec};
use crate::node_ref::NodeRef;
use carbide_tree::{ChildCount, NodeLimit, Tree, TreeError, TreeNode};
use carbide_types::TypeId;

/// Builds an `AstBuffer` from nodes given in post-order: every node comes after its children, so the last
/// node is the root. A node that cannot be added is reported by `finish`, and the nodes after it are ignored.
#[derive(Debug)]
pub struct AstBuilder {
    tree_builder: DeferredTreeBuilder<AstNode>,
}

impl Default for AstBuilder {
    fn default() -> Self {
        Self::with_limit(NodeLimit::default())
    }
}

impl AstBuilder {
    /// A builder whose buffer may hold as many nodes as the representation allows.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A builder whose buffer, and every buffer made from that one, may hold at most `limit` nodes.
    #[must_use]
    pub fn with_limit(limit: NodeLimit) -> Self {
        Self {
            tree_builder: DeferredTreeBuilder::new(limit),
        }
    }

    #[must_use]
    pub fn push(mut self, spec: NodeSpec) -> Self {
        let (node, child_count): (AstNode, ChildCount) = spec.into_parts();
        self.tree_builder.push(node, child_count);
        self
    }

    /// The buffer that holds the nodes.
    ///
    /// # Errors
    ///
    /// If a node has more children than there are earlier nodes without a parent, if a node other than the last
    /// has no parent, if there are no nodes, or if there are more than the limit allows.
    pub fn finish(self) -> Result<AstBuffer, AstError> {
        AstBuffer::within_limit(self.tree_builder.finish()?)
    }
}

/// A tree of nodes. Children come before their parents, so the root is the last node, and every other node is
/// the child of exactly one node.
#[derive(Debug, Clone, PartialEq)]
pub struct AstBuffer {
    tree: Tree<AstNode>,
}

impl AstBuffer {
    #[must_use]
    pub fn root(&self) -> NodeRef<'_> {
        NodeRef::new(self.tree.root())
    }

    /// The most nodes that this buffer, and any buffer made from it, may hold.
    #[must_use]
    pub const fn limit(&self) -> NodeLimit {
        self.tree.limit()
    }

    /// Every node, children before their parents.
    pub fn node_refs(&self) -> impl ExactSizeIterator<Item = NodeRef<'_>> {
        self.tree.nodes().map(NodeRef::new)
    }

    /// Copies the subtree below `subtree_root` into a buffer of its own.
    ///
    /// # Errors
    ///
    /// If `subtree_root` belongs to another buffer.
    pub fn extract_subtree(&self, subtree_root: NodeRef<'_>) -> Result<AstBuffer, AstError> {
        Ok(Self {
            tree: self.tree.subtree(subtree_root.into_tree_node())?,
        })
    }

    /// A copy of this buffer in which the subtree below `target` is replaced by a copy of `replacement`. This
    /// buffer, and every node reference into it, stays as it was.
    ///
    /// # Errors
    ///
    /// If `target` belongs to another buffer, if `replacement` has another type than `target`, or if the result
    /// would hold more nodes than the limit of this buffer allows.
    pub fn with_subtree_replaced(&self, target: NodeRef<'_>, replacement: &AstBuffer) -> Result<AstBuffer, AstError> {
        // Before the types are compared: the type of a node of another buffer says nothing about this one.
        self.tree.check_owns(target.into_tree_node())?;
        let found: TypeId = replacement.root().type_id();
        if target.type_id() != found {
            return Err(AstError::TypeMismatch {
                expected: target.type_id(),
                found,
            });
        }
        Self::within_limit(
            self.tree
                .with_subtree_replaced(target.into_tree_node(), &replacement.tree)?,
        )
    }

    /// The buffer of `tree`, unless it has more nodes than its limit allows, counting those of its patterns, which
    /// are not nodes of the tree itself.
    fn within_limit(tree: Tree<AstNode>) -> Result<Self, AstError> {
        let node_count: usize = tree
            .nodes()
            .map(|node: TreeNode<'_, AstNode>| node.item().node_count())
            .sum();
        if tree.limit().allows(node_count) {
            Ok(Self { tree })
        } else {
            Err(TreeError::TooManyNodes.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::callee::Builtin;
    use crate::kind::NodeKind;
    use crate::literal::LiteralValue;
    use crate::name::VariableName;
    use crate::pattern::{MatchPattern, MatchPatternBuilder, MatchPatternSpec};

    impl NodeSpec {
        fn f64_literal(value: f64) -> Self {
            Self::literal(LiteralValue::F64(value))
        }

        fn f64_call(builtin: Builtin) -> Self {
            Self::builtin_call(builtin, TypeId::F64)
        }
    }

    impl NodeKind {
        fn f64_literal(value: f64) -> Self {
            Self::Literal(LiteralValue::F64(value))
        }
    }

    impl AstBuffer {
        /// `(2.0 + 3.0)`
        fn sum() -> Self {
            AstBuilder::new()
                .push(NodeSpec::f64_literal(2.0))
                .push(NodeSpec::f64_literal(3.0))
                .push(NodeSpec::f64_call(Builtin::Add))
                .finish()
                .unwrap()
        }

        /// `((2.0 + 3.0) * 4.0)`
        fn product_of_sum() -> Self {
            AstBuilder::new()
                .push(NodeSpec::f64_literal(2.0))
                .push(NodeSpec::f64_literal(3.0))
                .push(NodeSpec::f64_call(Builtin::Add))
                .push(NodeSpec::f64_literal(4.0))
                .push(NodeSpec::f64_call(Builtin::Multiply))
                .finish()
                .unwrap()
        }

        fn single_leaf(value: f64) -> Self {
            AstBuilder::new().push(NodeSpec::f64_literal(value)).finish().unwrap()
        }

        /// A chain of `levels` nodes: a leaf below `levels - 1` square roots.
        fn chain(levels: u32) -> Self {
            let mut builder: AstBuilder = AstBuilder::new().push(NodeSpec::f64_literal(1.0));
            for _ in 1..levels {
                builder = builder.push(NodeSpec::f64_call(Builtin::SquareRoot));
            }
            builder.finish().unwrap()
        }
    }

    #[test]
    fn test_single_node_buffer() {
        let buffer: AstBuffer = AstBuffer::single_leaf(10.0);
        assert_eq!(buffer.node_refs().len(), 1);
        assert_eq!(buffer.root().type_id(), TypeId::F64);
        assert_eq!(buffer.root().children().count(), 0);
    }

    #[test]
    fn test_multi_node_buffer() {
        let buffer: AstBuffer = AstBuffer::product_of_sum();
        assert_eq!(buffer.node_refs().len(), 5);
        assert!(buffer
            .node_refs()
            .all(|node: NodeRef<'_>| node.type_id() == TypeId::F64));
    }

    #[test]
    fn test_children_come_in_order() {
        let buffer: AstBuffer = AstBuffer::product_of_sum();
        let children: Vec<NodeRef<'_>> = buffer.root().children().collect();
        assert_eq!(children.len(), 2);
        assert_eq!(children[1].kind(), &NodeKind::f64_literal(4.0));
        let grandchildren: Vec<NodeRef<'_>> = children[0].children().collect();
        assert_eq!(grandchildren.len(), 2);
        assert_eq!(grandchildren[0].kind(), &NodeKind::f64_literal(2.0));
        assert_eq!(grandchildren[1].kind(), &NodeKind::f64_literal(3.0));
    }

    #[test]
    fn test_builder_errors_are_tree_errors() {
        assert_eq!(AstBuilder::new().finish(), Err(AstError::Tree(TreeError::EmptyTree)));

        let builder: AstBuilder = AstBuilder::new()
            .push(NodeSpec::f64_literal(1.0))
            .push(NodeSpec::f64_call(Builtin::Add));
        assert!(matches!(
            builder.finish(),
            Err(AstError::Tree(TreeError::MissingChildren { .. }))
        ));

        let builder: AstBuilder = AstBuilder::new()
            .push(NodeSpec::f64_literal(1.0))
            .push(NodeSpec::f64_literal(2.0));
        assert!(matches!(
            builder.finish(),
            Err(AstError::Tree(TreeError::UnattachedSubtree { .. }))
        ));

        // The first refused node decides the error, and later nodes are ignored.
        let builder: AstBuilder = AstBuilder::new()
            .push(NodeSpec::f64_call(Builtin::Add))
            .push(NodeSpec::f64_literal(1.0));
        assert!(matches!(
            builder.finish(),
            Err(AstError::Tree(TreeError::MissingChildren { .. }))
        ));
    }

    #[test]
    fn test_limit_bounds_a_buffer_and_the_buffers_made_from_it() {
        let limited: AstBuffer = AstBuilder::with_limit(NodeLimit::new(3))
            .push(NodeSpec::f64_literal(2.0))
            .push(NodeSpec::f64_literal(3.0))
            .push(NodeSpec::f64_call(Builtin::Add))
            .finish()
            .unwrap();
        assert_eq!(limited.limit(), NodeLimit::new(3));
        assert_eq!(limited, AstBuffer::sum());

        let builder: AstBuilder = AstBuilder::with_limit(NodeLimit::new(3))
            .push(NodeSpec::f64_literal(2.0))
            .push(NodeSpec::f64_literal(3.0))
            .push(NodeSpec::f64_call(Builtin::Add))
            .push(NodeSpec::f64_call(Builtin::SquareRoot));
        assert_eq!(builder.finish(), Err(AstError::Tree(TreeError::TooManyNodes)));

        let leaf_node: NodeRef<'_> = limited.root().children().next().unwrap();
        assert_eq!(
            limited.with_subtree_replaced(leaf_node, &AstBuffer::sum()),
            Err(AstError::Tree(TreeError::TooManyNodes))
        );
        assert_eq!(limited.extract_subtree(leaf_node).unwrap().limit(), NodeLimit::new(3));
        assert_eq!(AstBuffer::single_leaf(1.0).limit(), NodeLimit::MAXIMUM);
    }

    #[test]
    fn test_limit_counts_the_nodes_of_patterns() {
        // Three nodes in the tree, and one in the pattern.
        let matching: fn(NodeLimit) -> Result<AstBuffer, AstError> = |limit: NodeLimit| {
            let pattern: MatchPattern = MatchPatternBuilder::new()
                .push(MatchPatternSpec::binding(VariableName::new("x").unwrap(), TypeId::F64))
                .finish()
                .unwrap();
            AstBuilder::with_limit(limit)
                .push(NodeSpec::f64_literal(1.0))
                .push(NodeSpec::f64_literal(2.0))
                .push(NodeSpec::match_arms(vec![pattern], TypeId::F64).unwrap())
                .finish()
        };
        assert_eq!(
            matching(NodeLimit::new(3)),
            Err(AstError::Tree(TreeError::TooManyNodes))
        );
        let exact: AstBuffer = matching(NodeLimit::new(4)).unwrap();
        let scrutinee: NodeRef<'_> = exact.root().children().next().unwrap();
        assert_eq!(
            exact.with_subtree_replaced(scrutinee, &AstBuffer::sum()),
            Err(AstError::Tree(TreeError::TooManyNodes))
        );
        assert!(exact
            .with_subtree_replaced(scrutinee, &AstBuffer::single_leaf(3.0))
            .is_ok());
    }

    #[test]
    fn test_deep_buffer_is_handled_without_recursion() {
        const LEVELS: u32 = 1_000_000;
        let deep: AstBuffer = AstBuffer::chain(LEVELS);
        assert_eq!(deep.node_refs().len(), LEVELS as usize);
        assert_eq!(deep.root().children().count(), 1);
        let copy: AstBuffer = deep.extract_subtree(deep.root()).unwrap();
        assert_eq!(copy, deep);
        let leaf: NodeRef<'_> = deep.node_refs().next().unwrap();
        assert_eq!(
            deep.with_subtree_replaced(leaf, &AstBuffer::single_leaf(2.0))
                .unwrap()
                .node_refs()
                .len(),
            deep.node_refs().len()
        );
    }

    #[test]
    fn test_extract_subtree() {
        let buffer: AstBuffer = AstBuffer::product_of_sum();
        let inner_sum: NodeRef<'_> = buffer.root().children().next().unwrap();
        assert_eq!(buffer.extract_subtree(inner_sum).unwrap(), AstBuffer::sum());
        assert_eq!(buffer.extract_subtree(buffer.root()).unwrap(), buffer);
        let single: NodeRef<'_> = inner_sum.children().nth(1).unwrap();
        assert_eq!(buffer.extract_subtree(single).unwrap(), AstBuffer::single_leaf(3.0));
    }

    #[test]
    fn test_replace_inner_node() {
        let buffer: AstBuffer = AstBuffer::product_of_sum();
        let inner_sum: NodeRef<'_> = buffer.root().children().next().unwrap();
        assert_eq!(
            buffer.with_subtree_replaced(inner_sum, &AstBuffer::sum()).unwrap(),
            buffer
        );

        let replaced: AstBuffer = buffer
            .with_subtree_replaced(inner_sum, &AstBuffer::single_leaf(9.0))
            .unwrap();
        assert_eq!(replaced.node_refs().len(), 3);
        assert_eq!(buffer.node_refs().len(), 5);

        let two: NodeRef<'_> = inner_sum.children().next().unwrap();
        let grown: AstBuffer = buffer.with_subtree_replaced(two, &AstBuffer::sum()).unwrap();
        assert_eq!(grown.node_refs().len(), 7);
    }

    #[test]
    fn test_replace_root() {
        let buffer: AstBuffer = AstBuffer::product_of_sum();
        assert_eq!(
            buffer.with_subtree_replaced(buffer.root(), &AstBuffer::sum()).unwrap(),
            AstBuffer::sum()
        );
    }

    #[test]
    fn test_replace_type_mismatch() {
        let buffer: AstBuffer = AstBuffer::product_of_sum();
        let boolean: AstBuffer = AstBuilder::new()
            .push(NodeSpec::literal(LiteralValue::Bool(true)))
            .finish()
            .unwrap();
        assert_eq!(
            buffer.with_subtree_replaced(buffer.root(), &boolean),
            Err(AstError::TypeMismatch {
                expected: TypeId::F64,
                found: TypeId::BOOL
            })
        );
    }

    #[test]
    fn test_nodes_of_other_buffers_are_rejected() {
        let buffer: AstBuffer = AstBuffer::product_of_sum();
        let other: AstBuffer = AstBuffer::product_of_sum();
        assert_eq!(buffer, other);
        assert_eq!(
            buffer.extract_subtree(other.root()),
            Err(AstError::Tree(TreeError::ForeignNode))
        );
        assert_eq!(
            buffer.with_subtree_replaced(other.root(), &AstBuffer::sum()),
            Err(AstError::Tree(TreeError::ForeignNode))
        );

        // A foreign node is reported as such even when its type does not match the replacement.
        let boolean: AstBuffer = AstBuilder::new()
            .push(NodeSpec::literal(LiteralValue::Bool(true)))
            .finish()
            .unwrap();
        assert_eq!(
            buffer.with_subtree_replaced(other.root(), &boolean),
            Err(AstError::Tree(TreeError::ForeignNode))
        );
    }
}

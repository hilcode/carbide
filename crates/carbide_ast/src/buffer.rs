use crate::child_count::ChildCount;
use crate::depth::Depth;
use crate::error::AstError;
use crate::kind::NodeKind;
use crate::literal::LiteralValue;
use crate::node::{AstNode, NodeSpec};
use crate::node_position::{NodePosition, NodeTable, SubtreeSize};
use crate::node_ref::NodeRef;
use carbide_types::TypeId;
use std::iter::from_fn;

/// Builds an `AstBuffer` from nodes given in post-order: every node comes after its children, so the last
/// node is the root. Nothing is checked until `finish`, which is the only place that establishes the tree.
#[derive(Debug, Default)]
pub struct AstBuilder {
    specs: Vec<NodeSpec>,
}

impl AstBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, spec: NodeSpec) -> &mut Self {
        self.specs.push(spec);
        self
    }

    /// Fails if a node has more children than there are earlier nodes without a parent, if a node other
    /// than the last has no parent, if there are no nodes, or if the tree is deeper than `Depth::MAXIMUM`.
    pub fn finish(self) -> Result<AstBuffer, AstError> {
        AstBuffer::from_specs(self.specs)
    }
}

/// The root of a subtree that has no parent yet.
#[derive(Debug, Clone, Copy)]
struct OpenSubtree {
    root: NodePosition,
    size: SubtreeSize,
    depth: Depth,
}

/// The subtrees that have no parent yet, in the order of their roots. A valid sequence of nodes ends with
/// exactly one.
#[derive(Debug, Default)]
struct OpenSubtrees(Vec<OpenSubtree>);

impl OpenSubtrees {
    /// Makes the last `child_count` open subtrees the children of the node at `position`, which becomes
    /// open itself, and returns it.
    fn adopt(&mut self, position: NodePosition, child_count: ChildCount) -> Result<OpenSubtree, AstError> {
        let mut size: SubtreeSize = SubtreeSize::LEAF;
        let mut deepest_child: Depth = Depth::EMPTY;
        let mut remaining: ChildCount = child_count;
        while let Some(fewer) = remaining.without_one_child() {
            let child: OpenSubtree = self.0.pop().ok_or(AstError::MissingChildren { position })?;
            size = size.plus(child.size);
            deepest_child = deepest_child.max(child.depth);
            remaining = fewer;
        }
        let depth: Depth = deepest_child.with_parent().ok_or(AstError::DepthLimitExceeded {
            maximum: Depth::MAXIMUM,
        })?;
        let adopter: OpenSubtree = OpenSubtree {
            root: position,
            size,
            depth,
        };
        self.0.push(adopter);
        Ok(adopter)
    }

    fn into_single_root(mut self) -> Result<OpenSubtree, AstError> {
        let root: OpenSubtree = self.0.pop().ok_or(AstError::EmptyAstBuffer)?;
        match self.0.first() {
            Some(unattached) => Err(AstError::UnattachedSubtree { root: unattached.root }),
            None => Ok(root),
        }
    }
}

/// A tree of nodes. Children come before their parents, so the root is the last node, and every other node is
/// the child of exactly one node.
#[derive(Debug, Clone, PartialEq)]
pub struct AstBuffer {
    nodes: NodeTable,
    depth: Depth,
}

impl AstBuffer {
    /// The one place that establishes that a sequence of nodes is a tree, and how deep it is.
    fn from_specs(specs: impl IntoIterator<Item = NodeSpec>) -> Result<Self, AstError> {
        let mut open_subtrees: OpenSubtrees = OpenSubtrees::default();
        let mut nodes: NodeTable = NodeTable::default();
        for spec in specs {
            let position: NodePosition = nodes.next_position();
            let subtree: OpenSubtree = open_subtrees.adopt(position, spec.child_count())?;
            nodes.push(AstNode::new(spec, subtree.size));
        }
        let root: OpenSubtree = open_subtrees.into_single_root()?;
        Ok(Self {
            nodes,
            depth: root.depth,
        })
    }

    pub(crate) fn node_at(&self, position: NodePosition) -> &AstNode {
        &self.nodes[position]
    }

    #[must_use]
    pub fn depth(&self) -> Depth {
        self.depth
    }

    #[must_use]
    pub fn root(&self) -> NodeRef<'_> {
        let last_position: NodePosition = self.nodes.next_position().before().expect("a buffer has a root");
        NodeRef::new(self, last_position)
    }

    /// Every node, children before their parents.
    pub fn node_refs(&self) -> impl ExactSizeIterator<Item = NodeRef<'_>> {
        self.nodes.positions().map(|position| NodeRef::new(self, position))
    }

    /// The nodes of the tree, each parent before its children, the first child's subtree before the second child.
    pub fn tree_preorder(&self) -> impl Iterator<Item = NodeRef<'_>> {
        let mut pending: Vec<NodeRef<'_>> = vec![self.root()];
        from_fn(move || {
            let node: NodeRef<'_> = pending.pop()?;
            pending.extend(node.children().collect::<Vec<NodeRef<'_>>>().into_iter().rev());
            Some(node)
        })
    }

    #[must_use]
    pub fn nodes_of_type(&self, target_type_id: TypeId) -> Vec<NodeRef<'_>> {
        self.node_refs()
            .filter(|node| node.type_id() == target_type_id)
            .collect()
    }

    /// Copies the subtree below `subtree_root` into a buffer of its own.
    pub fn extract_subtree(&self, subtree_root: NodeRef<'_>) -> Result<AstBuffer, AstError> {
        self.check_owns(subtree_root)?;
        let (_, within, _): (&[AstNode], &[AstNode], &[AstNode]) =
            self.nodes.split_around(subtree_root.subtree_range());
        Self::from_specs(within.iter().map(AstNode::to_spec))
    }

    /// A copy of this buffer in which the subtree below `target` is replaced by a copy of `replacement`. This
    /// buffer, and every node reference into it, stays as it was.
    pub fn with_subtree_replaced(&self, target: NodeRef<'_>, replacement: &AstBuffer) -> Result<AstBuffer, AstError> {
        self.check_owns(target)?;
        let found: TypeId = replacement.root().type_id();
        if target.type_id() != found {
            return Err(AstError::TypeMismatch {
                expected: target.type_id(),
                found,
            });
        }
        let (before, _, after): (&[AstNode], &[AstNode], &[AstNode]) = self.nodes.split_around(target.subtree_range());
        Self::from_specs(
            before
                .iter()
                .chain(replacement.nodes.iter())
                .chain(after)
                .map(AstNode::to_spec),
        )
    }

    /// A copy of this buffer in which the literal `target` has the value `literal`, which has the same type.
    pub fn with_literal_replaced(&self, target: NodeRef<'_>, literal: LiteralValue) -> Result<AstBuffer, AstError> {
        self.check_owns(target)?;
        if !matches!(target.kind(), NodeKind::Literal(_)) {
            return Err(AstError::NotALiteral {
                position: target.position(),
            });
        }
        let found: TypeId = literal.type_id();
        if target.type_id() != found {
            return Err(AstError::TypeMismatch {
                expected: target.type_id(),
                found,
            });
        }
        let (before, _, after): (&[AstNode], &[AstNode], &[AstNode]) = self.nodes.split_around(target.subtree_range());
        Self::from_specs(
            before
                .iter()
                .map(AstNode::to_spec)
                .chain([NodeSpec::literal(literal)])
                .chain(after.iter().map(AstNode::to_spec)),
        )
    }

    /// How many nodes the tree has.
    #[must_use]
    pub fn node_count(&self) -> u32 {
        self.nodes.len()
    }

    fn check_owns(&self, node: NodeRef<'_>) -> Result<(), AstError> {
        if node.belongs_to(self) {
            Ok(())
        } else {
            Err(AstError::ForeignNode)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::{BinaryOperator, Operator, UnaryOperator};

    fn leaf(value: f64) -> NodeSpec {
        NodeSpec::literal(LiteralValue::F64(value))
    }

    fn operator(operator: impl Into<Operator>) -> NodeSpec {
        NodeSpec::operator_call(operator.into(), TypeId::F64)
    }

    fn literal_kind(value: f64) -> NodeKind {
        NodeKind::Literal(LiteralValue::F64(value))
    }

    /// `(2.0 + 3.0)`
    fn sum() -> AstBuffer {
        let mut builder: AstBuilder = AstBuilder::new();
        builder
            .push(leaf(2.0))
            .push(leaf(3.0))
            .push(operator(BinaryOperator::Add));
        builder.finish().unwrap()
    }

    /// `((2.0 + 3.0) * 4.0)`
    fn product_of_sum() -> AstBuffer {
        let mut builder: AstBuilder = AstBuilder::new();
        builder
            .push(leaf(2.0))
            .push(leaf(3.0))
            .push(operator(BinaryOperator::Add))
            .push(leaf(4.0))
            .push(operator(BinaryOperator::Multiply));
        builder.finish().unwrap()
    }

    fn single_leaf(value: f64) -> AstBuffer {
        let mut builder: AstBuilder = AstBuilder::new();
        builder.push(leaf(value));
        builder.finish().unwrap()
    }

    /// A chain of `levels` nodes: a leaf below `levels - 1` square roots.
    fn chain(levels: u32) -> Result<AstBuffer, AstError> {
        let mut builder: AstBuilder = AstBuilder::new();
        builder.push(leaf(1.0));
        for _ in 1..levels {
            builder.push(operator(UnaryOperator::SquareRoot));
        }
        builder.finish()
    }

    #[test]
    fn test_single_node_buffer() {
        let buffer: AstBuffer = single_leaf(10.0);
        assert_eq!(buffer.node_refs().len(), 1);
        assert_eq!(buffer.root().type_id(), TypeId::F64);
        assert_eq!(buffer.root().children().count(), 0);
        assert_eq!(buffer.nodes_of_type(TypeId::F64).len(), 1);
        assert!(buffer.nodes_of_type(TypeId::BOOL).is_empty());
    }

    #[test]
    fn test_multi_node_buffer() {
        let buffer: AstBuffer = product_of_sum();
        assert_eq!(buffer.node_refs().len(), 5);
        assert_eq!(buffer.nodes_of_type(TypeId::F64).len(), 5);
        assert!(buffer.depth() > sum().depth());
        assert!(sum().depth() > single_leaf(1.0).depth());
    }

    #[test]
    fn test_children_come_in_order() {
        let buffer: AstBuffer = product_of_sum();
        let children: Vec<NodeRef<'_>> = buffer.root().children().collect();
        assert_eq!(children.len(), 2);
        assert_eq!(children[1].kind(), &literal_kind(4.0));
        let grandchildren: Vec<NodeRef<'_>> = children[0].children().collect();
        assert_eq!(grandchildren.len(), 2);
        assert_eq!(grandchildren[0].kind(), &literal_kind(2.0));
        assert_eq!(grandchildren[1].kind(), &literal_kind(3.0));
    }

    #[test]
    fn test_builder_errors() {
        assert_eq!(AstBuilder::new().finish(), Err(AstError::EmptyAstBuffer));

        let mut builder: AstBuilder = AstBuilder::new();
        builder.push(leaf(1.0)).push(operator(BinaryOperator::Add));
        assert_eq!(
            builder.finish(),
            Err(AstError::MissingChildren {
                position: NodePosition::new(1)
            })
        );

        let mut builder: AstBuilder = AstBuilder::new();
        builder
            .push(leaf(1.0))
            .push(leaf(2.0))
            .push(NodeSpec::function_call("sum", TypeId::F64, ChildCount::new(3)));
        assert_eq!(
            builder.finish(),
            Err(AstError::MissingChildren {
                position: NodePosition::new(2)
            })
        );

        let mut builder: AstBuilder = AstBuilder::new();
        builder.push(leaf(1.0)).push(leaf(2.0));
        assert_eq!(
            builder.finish(),
            Err(AstError::UnattachedSubtree {
                root: NodePosition::new(0)
            })
        );

        let mut builder: AstBuilder = AstBuilder::new();
        builder
            .push(leaf(1.0))
            .push(leaf(2.0))
            .push(leaf(3.0))
            .push(operator(BinaryOperator::Add));
        assert_eq!(
            builder.finish(),
            Err(AstError::UnattachedSubtree {
                root: NodePosition::new(0)
            })
        );
    }

    #[test]
    fn test_depth_limit() {
        let deepest: AstBuffer = chain(256).unwrap();
        assert_eq!(deepest.depth(), Depth::MAXIMUM);
        assert_eq!(deepest.node_refs().len(), 256);
        assert_eq!(
            chain(257),
            Err(AstError::DepthLimitExceeded {
                maximum: Depth::MAXIMUM
            })
        );
    }

    #[test]
    fn test_extract_subtree() {
        let buffer: AstBuffer = product_of_sum();
        let inner_sum: NodeRef<'_> = buffer.root().children().next().unwrap();
        assert_eq!(buffer.extract_subtree(inner_sum).unwrap(), sum());
        assert_eq!(buffer.extract_subtree(buffer.root()).unwrap(), buffer);
        let single: NodeRef<'_> = inner_sum.children().nth(1).unwrap();
        assert_eq!(buffer.extract_subtree(single).unwrap(), single_leaf(3.0));
    }

    #[test]
    fn test_replace_inner_node() {
        let buffer: AstBuffer = product_of_sum();
        let inner_sum: NodeRef<'_> = buffer.root().children().next().unwrap();
        assert_eq!(buffer.with_subtree_replaced(inner_sum, &sum()).unwrap(), buffer);

        let replaced: AstBuffer = buffer.with_subtree_replaced(inner_sum, &single_leaf(9.0)).unwrap();
        assert_eq!(replaced.node_refs().len(), 3);
        assert_eq!(buffer.node_refs().len(), 5);

        let two: NodeRef<'_> = inner_sum.children().next().unwrap();
        let grown: AstBuffer = buffer.with_subtree_replaced(two, &sum()).unwrap();
        assert_eq!(grown.node_refs().len(), 7);
        assert!(grown.depth() > buffer.depth());
    }

    #[test]
    fn test_replace_root() {
        let buffer: AstBuffer = product_of_sum();
        assert_eq!(buffer.with_subtree_replaced(buffer.root(), &sum()).unwrap(), sum());
    }

    #[test]
    fn test_replace_beyond_depth_limit() {
        let buffer: AstBuffer = sum();
        let left_leaf: NodeRef<'_> = buffer.root().children().next().unwrap();
        assert_eq!(
            buffer.with_subtree_replaced(left_leaf, &chain(256).unwrap()),
            Err(AstError::DepthLimitExceeded {
                maximum: Depth::MAXIMUM
            })
        );
    }

    #[test]
    fn test_replace_type_mismatch() {
        let buffer: AstBuffer = product_of_sum();
        let mut builder: AstBuilder = AstBuilder::new();
        builder.push(NodeSpec::literal(LiteralValue::Bool(true)));
        let boolean: AstBuffer = builder.finish().unwrap();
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
        let buffer: AstBuffer = product_of_sum();
        let other: AstBuffer = product_of_sum();
        assert_eq!(buffer, other);
        assert_eq!(buffer.extract_subtree(other.root()), Err(AstError::ForeignNode));
        assert_eq!(
            buffer.with_subtree_replaced(other.root(), &sum()),
            Err(AstError::ForeignNode)
        );
    }

    #[test]
    fn test_node_count_counts_every_node() {
        assert_eq!(sum().node_count(), 3);
        assert_eq!(product_of_sum().node_count(), 5);
    }

    #[test]
    fn test_literal_replacement_changes_only_that_literal() {
        let buffer: AstBuffer = sum();
        let first: NodeRef<'_> = buffer.root().children().next().unwrap();
        let replaced: AstBuffer = buffer.with_literal_replaced(first, LiteralValue::F64(7.0)).unwrap();
        let literals: Vec<NodeKind> = replaced
            .node_refs()
            .map(|node: NodeRef<'_>| node.kind().clone())
            .collect();
        assert_eq!(literals[0], literal_kind(7.0));
        assert_eq!(literals[1], literal_kind(3.0));
        assert_eq!(replaced.node_count(), buffer.node_count());
        assert_eq!(buffer, sum());
    }

    #[test]
    fn test_literal_replacement_errors() {
        let buffer: AstBuffer = sum();
        let first: NodeRef<'_> = buffer.root().children().next().unwrap();
        assert_eq!(
            buffer.with_literal_replaced(first, LiteralValue::Bool(true)),
            Err(AstError::TypeMismatch {
                expected: TypeId::F64,
                found: TypeId::BOOL
            })
        );
        assert!(matches!(
            buffer.with_literal_replaced(buffer.root(), LiteralValue::F64(1.0)),
            Err(AstError::NotALiteral { .. })
        ));
        let other: AstBuffer = sum();
        assert_eq!(
            buffer.with_literal_replaced(other.root(), LiteralValue::F64(1.0)),
            Err(AstError::ForeignNode)
        );
    }

    #[test]
    fn test_node_references_are_equal_only_within_one_buffer() {
        let buffer: AstBuffer = sum();
        let other: AstBuffer = sum();
        assert_eq!(buffer.root(), buffer.root());
        assert_ne!(buffer.root(), other.root());
        assert_ne!(buffer.root(), buffer.root().children().next().unwrap());
    }
}

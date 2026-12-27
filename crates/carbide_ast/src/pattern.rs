//! The patterns of `match` arms. A pattern is a tree of its own, stored flat like an `AstBuffer`.

use crate::deferred::DeferredTreeBuilder;
use crate::error::AstError;
use crate::name::VariableName;
use carbide_tree::{ChildCount, NodeLimit, Tree, TreeNode};
use carbide_types::{Arity, TypeId, VariantIndex};

/// Which of the ways to build a value of a type is meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConstructorKind {
    Struct,
    NewType,
    Variant(VariantIndex),
}

/// What one node of a pattern matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchPatternKind {
    /// Matches any value and names it.
    Binding(VariableName),
    /// Matches the values that the constructor builds, whose parts match the children.
    Constructor(ConstructorKind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MatchPatternNode {
    type_id: TypeId,
    kind: MatchPatternKind,
}

/// What a caller says about a node of a pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchPatternSpec {
    node: MatchPatternNode,
    child_count: ChildCount,
}

impl MatchPatternSpec {
    #[must_use]
    pub const fn binding(variable_name: VariableName, type_id: TypeId) -> Self {
        Self {
            node: MatchPatternNode {
                type_id,
                kind: MatchPatternKind::Binding(variable_name),
            },
            child_count: ChildCount::NONE,
        }
    }

    #[must_use]
    pub const fn constructor(constructor_kind: ConstructorKind, type_id: TypeId, part_count: Arity) -> Self {
        Self {
            node: MatchPatternNode {
                type_id,
                kind: MatchPatternKind::Constructor(constructor_kind),
            },
            child_count: part_count.child_count(),
        }
    }
}

/// Builds a `MatchPattern` from nodes given in post-order.
#[derive(Debug)]
pub struct MatchPatternBuilder {
    tree_builder: DeferredTreeBuilder<MatchPatternNode>,
}

impl Default for MatchPatternBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl MatchPatternBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self {
            tree_builder: DeferredTreeBuilder::new(NodeLimit::MAXIMUM),
        }
    }

    #[must_use]
    pub fn push(mut self, spec: MatchPatternSpec) -> Self {
        self.tree_builder.push(spec.node, spec.child_count);
        self
    }

    /// The pattern that the nodes form.
    ///
    /// # Errors
    ///
    /// Unless the nodes form exactly one tree.
    pub fn finish(self) -> Result<MatchPattern, AstError> {
        Ok(MatchPattern {
            tree: self.tree_builder.finish()?,
        })
    }
}

/// The pattern of one arm of a `match`.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchPattern {
    tree: Tree<MatchPatternNode>,
}

impl MatchPattern {
    #[must_use]
    pub fn root(&self) -> MatchPatternRef<'_> {
        MatchPatternRef(self.tree.root())
    }

    pub(crate) fn node_count(&self) -> usize {
        self.tree.nodes().len()
    }
}

/// A node of a pattern.
#[derive(Debug, Clone, Copy)]
pub struct MatchPatternRef<'pattern>(TreeNode<'pattern, MatchPatternNode>);

impl<'pattern> MatchPatternRef<'pattern> {
    /// The type of the values that the node matches.
    #[must_use]
    pub fn type_id(self) -> TypeId {
        self.0.item().type_id
    }

    #[must_use]
    pub fn kind(self) -> &'pattern MatchPatternKind {
        &self.0.item().kind
    }

    /// The patterns of the parts, in order.
    pub fn children(self) -> impl DoubleEndedIterator<Item = MatchPatternRef<'pattern>> + ExactSizeIterator {
        self.0.children().map(MatchPatternRef)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use carbide_tree::TreeError;

    #[test]
    fn test_binding_is_a_single_node() {
        let name: VariableName = VariableName::new("x").unwrap();
        let pattern: MatchPattern = MatchPatternBuilder::new()
            .push(MatchPatternSpec::binding(name.clone(), TypeId::F64))
            .finish()
            .unwrap();
        assert_eq!(pattern.root().type_id(), TypeId::F64);
        assert_eq!(pattern.root().kind(), &MatchPatternKind::Binding(name));
        assert_eq!(pattern.root().children().len(), 0);
    }

    #[test]
    fn test_constructor_has_its_parts_in_order() {
        let pattern: MatchPattern = MatchPatternBuilder::new()
            .push(MatchPatternSpec::binding(VariableName::new("x").unwrap(), TypeId::F64))
            .push(MatchPatternSpec::binding(VariableName::new("y").unwrap(), TypeId::I32))
            .push(MatchPatternSpec::constructor(
                ConstructorKind::Struct,
                TypeId::BOOL,
                Arity::TWO,
            ))
            .finish()
            .unwrap();
        assert_eq!(
            pattern.root().kind(),
            &MatchPatternKind::Constructor(ConstructorKind::Struct)
        );
        let part_type_ids: Vec<TypeId> = pattern.root().children().map(MatchPatternRef::type_id).collect();
        assert_eq!(part_type_ids, [TypeId::F64, TypeId::I32]);
    }

    #[test]
    fn test_nodes_that_do_not_form_a_tree_are_rejected() {
        assert_eq!(
            MatchPatternBuilder::default().finish(),
            Err(AstError::Tree(TreeError::EmptyTree))
        );
        let builder: MatchPatternBuilder = MatchPatternBuilder::new()
            .push(MatchPatternSpec::constructor(
                ConstructorKind::NewType,
                TypeId::BOOL,
                Arity::ONE,
            ))
            .push(MatchPatternSpec::binding(VariableName::new("x").unwrap(), TypeId::F64));
        assert!(matches!(
            builder.finish(),
            Err(AstError::Tree(TreeError::MissingChildren { .. }))
        ));
    }
}

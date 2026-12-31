use crate::callee::Callee;
use crate::kind::NodeKind;
use crate::name::VariableName;
use crate::pattern::{ConstructorKind, MatchPattern};
use carbide_tree::ChildCount;
use carbide_types::{Arity, Builtin, CollectionFunction, FieldIndex, FunctionName, LiteralValue, TypeId};

/// What a caller says about a node. Where the node sits in the tree follows from the order in which an
/// `AstBuilder` is given its nodes, so a spec has no position and no size.
#[derive(Debug, Clone, PartialEq)]
pub struct NodeSpec {
    type_id: TypeId,
    kind: NodeKind,
    child_count: ChildCount,
}

impl NodeSpec {
    #[must_use]
    pub const fn literal(literal_value: LiteralValue) -> Self {
        Self {
            type_id: literal_value.type_id(),
            kind: NodeKind::Literal(literal_value),
            child_count: ChildCount::NONE,
        }
    }

    #[must_use]
    pub const fn variable(variable_name: VariableName, type_id: TypeId) -> Self {
        Self {
            type_id,
            kind: NodeKind::Variable(variable_name),
            child_count: ChildCount::NONE,
        }
    }

    /// A call of a builtin, which has as many children as the builtin has arguments. Whether the
    /// children have the types that the builtin accepts is for the type checker to decide.
    #[must_use]
    pub const fn builtin_call(builtin: Builtin, return_type_id: TypeId) -> Self {
        Self {
            type_id: return_type_id,
            kind: NodeKind::Call(Callee::Builtin(builtin)),
            child_count: builtin.arity().child_count(),
        }
    }

    #[must_use]
    pub const fn function_call(function_name: FunctionName, return_type_id: TypeId, argument_count: Arity) -> Self {
        Self {
            type_id: return_type_id,
            kind: NodeKind::Call(Callee::Function(function_name)),
            child_count: argument_count.child_count(),
        }
    }

    /// A `let` of one variable, whose type is that of its body.
    #[must_use]
    pub const fn local_let(variable_name: VariableName, body_type_id: TypeId) -> Self {
        Self {
            type_id: body_type_id,
            kind: NodeKind::Let(variable_name),
            child_count: ChildCount::TWO,
        }
    }

    #[must_use]
    pub const fn conditional(type_id: TypeId) -> Self {
        Self {
            type_id,
            kind: NodeKind::If,
            child_count: ChildCount::new(3),
        }
    }

    /// A value of the type `type_id`, built by one of its constructors.
    #[must_use]
    pub const fn construct(constructor_kind: ConstructorKind, type_id: TypeId, part_count: Arity) -> Self {
        Self {
            type_id,
            kind: NodeKind::Construct(constructor_kind),
            child_count: part_count.child_count(),
        }
    }

    #[must_use]
    pub const fn field_access(field_index: FieldIndex, field_type_id: TypeId) -> Self {
        Self {
            type_id: field_type_id,
            kind: NodeKind::FieldAccess(field_index),
            child_count: ChildCount::ONE,
        }
    }

    /// A `match` with one arm for each pattern, or `None` if there are no patterns.
    ///
    /// # Panics
    ///
    /// If there are 2^32 - 1 patterns or more.
    #[must_use]
    pub fn match_arms(patterns: Vec<MatchPattern>, type_id: TypeId) -> Option<Self> {
        if patterns.is_empty() {
            return None;
        }
        // The scrutinee, and then one body for each arm.
        let child_count: ChildCount = ChildCount::of(patterns.len() + 1);
        Some(Self {
            type_id,
            kind: NodeKind::Match(patterns),
            child_count,
        })
    }

    /// A call of a built-in function on collections, which has `argument_count` children.
    #[must_use]
    pub const fn collection_call(function: CollectionFunction, return_type_id: TypeId, argument_count: Arity) -> Self {
        Self {
            type_id: return_type_id,
            kind: NodeKind::Call(Callee::Collection(function)),
            child_count: argument_count.child_count(),
        }
    }

    /// The list, of the type `type_id`, of its children.
    #[must_use]
    pub const fn list(type_id: TypeId, element_count: Arity) -> Self {
        Self {
            type_id,
            kind: NodeKind::List,
            child_count: element_count.child_count(),
        }
    }

    /// The empty collection of the type `type_id`.
    #[must_use]
    pub const fn empty(type_id: TypeId) -> Self {
        Self {
            type_id,
            kind: NodeKind::Empty,
            child_count: ChildCount::NONE,
        }
    }

    /// `map` of `callee`, which gives a list of the type `type_id`.
    #[must_use]
    pub const fn map(callee: Callee, type_id: TypeId) -> Self {
        Self {
            type_id,
            kind: NodeKind::Map(callee),
            child_count: ChildCount::ONE,
        }
    }

    /// `fold` of `callee`, whose accumulated value has the type `type_id`.
    #[must_use]
    pub const fn fold(callee: Callee, type_id: TypeId) -> Self {
        Self {
            type_id,
            kind: NodeKind::Fold(callee),
            child_count: ChildCount::TWO,
        }
    }

    /// The node, and how many children it has.
    #[must_use]
    pub(crate) fn into_parts(self) -> (AstNode, ChildCount) {
        let node: AstNode = AstNode {
            type_id: self.type_id,
            kind: self.kind,
        };
        (node, self.child_count)
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) const fn child_count(&self) -> ChildCount {
        self.child_count
    }
}

/// A node as a buffer stores it. Its children and the size of its subtree are known to the tree that holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct AstNode {
    type_id: TypeId,
    kind: NodeKind,
}

impl AstNode {
    #[must_use]
    pub(crate) const fn type_id(&self) -> TypeId {
        self.type_id
    }

    #[must_use]
    pub(crate) const fn kind(&self) -> &NodeKind {
        &self.kind
    }

    /// How many nodes this one counts as towards a `NodeLimit`: itself, and those of its patterns.
    pub(crate) fn node_count(&self) -> usize {
        match &self.kind {
            NodeKind::Match(patterns) => 1 + patterns.iter().map(MatchPattern::node_count).sum::<usize>(),
            _ => 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pattern::{MatchPatternBuilder, MatchPatternSpec};
    use carbide_types::CollectionFunction;

    #[test]
    fn test_variable_spec_is_a_leaf_of_the_given_type() {
        let spec: NodeSpec = NodeSpec::variable(VariableName::new("x").unwrap(), TypeId::F64);

        assert_eq!(spec.type_id, TypeId::F64);
        assert_eq!(spec.kind, NodeKind::Variable(VariableName::new("x").unwrap()));
        assert_eq!(spec.child_count(), ChildCount::NONE);
    }

    #[test]
    fn test_builtin_call_has_the_arity_of_the_builtin() {
        assert_eq!(
            NodeSpec::builtin_call(Builtin::Not, TypeId::BOOL).child_count(),
            ChildCount::ONE
        );
        assert_eq!(
            NodeSpec::builtin_call(Builtin::Add, TypeId::F64).child_count(),
            ChildCount::TWO
        );
    }

    #[test]
    fn test_child_counts_follow_the_kind_of_node() {
        let name: VariableName = VariableName::new("x").unwrap();
        assert_eq!(NodeSpec::local_let(name, TypeId::F64).child_count(), ChildCount::TWO);
        assert_eq!(NodeSpec::conditional(TypeId::F64).child_count(), ChildCount::new(3));
        assert_eq!(
            NodeSpec::construct(ConstructorKind::Struct, TypeId::F64, Arity::of(4)).child_count(),
            ChildCount::new(4)
        );
        assert_eq!(NodeSpec::match_arms(Vec::new(), TypeId::F64), None);
        let pattern: MatchPattern = MatchPatternBuilder::new()
            .push(MatchPatternSpec::binding(VariableName::new("y").unwrap(), TypeId::F64))
            .finish()
            .unwrap();
        assert_eq!(
            NodeSpec::match_arms(vec![pattern], TypeId::F64).unwrap().child_count(),
            ChildCount::TWO
        );
    }

    #[test]
    fn test_function_call_has_the_given_argument_count() {
        let spec: NodeSpec = NodeSpec::function_call(FunctionName::new("area").unwrap(), TypeId::F64, Arity::of(3));
        assert_eq!(spec.child_count(), ChildCount::new(3));
        assert_eq!(
            spec.kind,
            NodeKind::Call(Callee::Function(FunctionName::new("area").unwrap()))
        );
    }

    #[test]
    fn test_collection_specs_have_a_child_for_each_operand() {
        let call: NodeSpec = NodeSpec::collection_call(CollectionFunction::MapInsert, TypeId::F64, Arity::of(3));
        assert_eq!(call.child_count(), ChildCount::new(3));
        assert_eq!(
            call.kind,
            NodeKind::Call(Callee::Collection(CollectionFunction::MapInsert))
        );
        assert_eq!(
            NodeSpec::list(TypeId::F64, Arity::of(4)).child_count(),
            ChildCount::new(4)
        );
        assert_eq!(NodeSpec::empty(TypeId::F64).child_count(), ChildCount::NONE);
        let not: Callee = Callee::Builtin(Builtin::Not);
        assert_eq!(NodeSpec::map(not.clone(), TypeId::F64).child_count(), ChildCount::ONE);
        assert_eq!(NodeSpec::fold(not, TypeId::F64).child_count(), ChildCount::TWO);
    }
}

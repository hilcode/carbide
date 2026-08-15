use crate::callee::{Builtin, Callee};
use crate::child_count::ChildCount;
use crate::kind::NodeKind;
use crate::literal::LiteralValue;
use crate::name::{FunctionName, VariableName};
use crate::node_position::SubtreeSize;
use carbide_types::TypeId;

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
    pub fn literal(literal_value: LiteralValue) -> Self {
        Self {
            type_id: literal_value.type_id(),
            kind: NodeKind::Literal(literal_value),
            child_count: ChildCount::NONE,
        }
    }

    #[must_use]
    pub fn variable(variable_name: impl Into<VariableName>, type_id: TypeId) -> Self {
        Self {
            type_id,
            kind: NodeKind::Variable(variable_name.into()),
            child_count: ChildCount::NONE,
        }
    }

    /// A call of a builtin, which has as many children as the builtin has arguments. Whether the
    /// children have the types that the builtin accepts is for the type checker to decide.
    #[must_use]
    pub fn builtin_call(builtin: Builtin, return_type_id: TypeId) -> Self {
        Self {
            type_id: return_type_id,
            kind: NodeKind::Call {
                callee: Callee::Builtin(builtin),
            },
            child_count: builtin.arity(),
        }
    }

    #[must_use]
    pub fn function_call(
        function_name: impl Into<FunctionName>,
        return_type_id: TypeId,
        argument_count: ChildCount,
    ) -> Self {
        Self {
            type_id: return_type_id,
            kind: NodeKind::Call {
                callee: Callee::Function(function_name.into()),
            },
            child_count: argument_count,
        }
    }

    pub(crate) fn child_count(&self) -> ChildCount {
        self.child_count
    }
}

/// A node as a buffer stores it: its spec, and the size of the subtree that it is the root of. The subtree is
/// the run of that many nodes that ends at this node.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AstNode {
    spec: NodeSpec,
    subtree_size: SubtreeSize,
}

impl AstNode {
    pub(crate) fn new(spec: NodeSpec, subtree_size: SubtreeSize) -> Self {
        Self { spec, subtree_size }
    }

    pub(crate) fn to_spec(&self) -> NodeSpec {
        self.spec.clone()
    }

    pub(crate) fn type_id(&self) -> TypeId {
        self.spec.type_id
    }

    pub(crate) fn kind(&self) -> &NodeKind {
        &self.spec.kind
    }

    pub(crate) fn child_count(&self) -> ChildCount {
        self.spec.child_count
    }

    pub(crate) fn subtree_size(&self) -> SubtreeSize {
        self.subtree_size
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_variable_spec_is_a_leaf_of_the_given_type() {
        let spec: NodeSpec = NodeSpec::variable("x", TypeId::F64);

        assert_eq!(spec.type_id, TypeId::F64);
        assert_eq!(spec.kind, NodeKind::Variable(VariableName::new("x")));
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
    fn test_function_call_has_the_given_argument_count() {
        let spec: NodeSpec = NodeSpec::function_call("area", TypeId::F64, ChildCount::new(3));
        assert_eq!(spec.child_count(), ChildCount::new(3));
        assert_eq!(
            spec.kind,
            NodeKind::Call {
                callee: Callee::Function(FunctionName::new("area"))
            }
        );
    }
}

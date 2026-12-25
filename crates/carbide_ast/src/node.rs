use crate::callee::{Builtin, Callee};
use crate::kind::NodeKind;
use crate::literal::LiteralValue;
use crate::name::{FunctionName, VariableName};
use carbide_tree::ChildCount;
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
            child_count: builtin.arity(),
        }
    }

    #[must_use]
    pub const fn function_call(
        function_name: FunctionName,
        return_type_id: TypeId,
        argument_count: ChildCount,
    ) -> Self {
        Self {
            type_id: return_type_id,
            kind: NodeKind::Call(Callee::Function(function_name)),
            child_count: argument_count,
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn test_function_call_has_the_given_argument_count() {
        let spec: NodeSpec =
            NodeSpec::function_call(FunctionName::new("area").unwrap(), TypeId::F64, ChildCount::new(3));
        assert_eq!(spec.child_count(), ChildCount::new(3));
        assert_eq!(
            spec.kind,
            NodeKind::Call(Callee::Function(FunctionName::new("area").unwrap()))
        );
    }
}

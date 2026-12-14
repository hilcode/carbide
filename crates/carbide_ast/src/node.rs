use crate::builtin::{BinaryOperator, CollectionOperation, Operator, UnaryOperator};
use crate::callee::{Callee, FunctionReference};
use crate::child_count::ChildCount;
use crate::kind::NodeKind;
use crate::literal::LiteralValue;
use crate::name::{FunctionName, VariableName};
use crate::node_position::SubtreeSize;
use crate::pattern::MatchPattern;
use carbide_types::{TypeId, VariantIndex};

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

    /// A call of an operator, which has as many children as the operator has operands. Whether the children
    /// have the types that the operator accepts is for the type checker to decide.
    #[must_use]
    pub fn operator_call(operator: Operator, return_type_id: TypeId) -> Self {
        Self {
            type_id: return_type_id,
            kind: NodeKind::Call {
                callee: Callee::Operator(operator),
            },
            child_count: operator.arity(),
        }
    }

    #[must_use]
    pub fn collection_call(operation: CollectionOperation, return_type_id: TypeId, argument_count: ChildCount) -> Self {
        Self {
            type_id: return_type_id,
            kind: NodeKind::Call {
                callee: Callee::Collection(operation),
            },
            child_count: argument_count,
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

    #[must_use]
    pub fn host_call(
        function_name: impl Into<FunctionName>,
        return_type_id: TypeId,
        argument_count: ChildCount,
    ) -> Self {
        Self {
            type_id: return_type_id,
            kind: NodeKind::Call {
                callee: Callee::Host(function_name.into()),
            },
            child_count: argument_count,
        }
    }

    /// A `let` of one variable. Its children are the value and the body, and it has the type of the body.
    #[must_use]
    pub fn local_let(variable_name: impl Into<VariableName>, body_type_id: TypeId) -> Self {
        Self {
            type_id: body_type_id,
            kind: NodeKind::LocalLet {
                variable_name: variable_name.into(),
            },
            child_count: ChildCount::TWO,
        }
    }

    /// An `if`. Its children are the condition, the consequent, and the alternative; the last two have `type_id`.
    #[must_use]
    pub fn if_branch(type_id: TypeId) -> Self {
        Self {
            type_id,
            kind: NodeKind::IfBranch,
            child_count: ChildCount::THREE,
        }
    }

    /// A struct value, with one child per field.
    #[must_use]
    pub fn construct_struct(struct_type_id: TypeId, child_count: ChildCount) -> Self {
        Self {
            type_id: struct_type_id,
            kind: NodeKind::ConstructStruct { struct_type_id },
            child_count,
        }
    }

    /// An enum value, with one child per payload type of the variant.
    #[must_use]
    pub fn construct_enum(enum_type_id: TypeId, variant_index: VariantIndex, child_count: ChildCount) -> Self {
        Self {
            type_id: enum_type_id,
            kind: NodeKind::ConstructEnum {
                enum_type_id,
                variant_index,
            },
            child_count,
        }
    }

    /// A new type value, whose one child is the wrapped value.
    #[must_use]
    pub fn construct_new_type(new_type_id: TypeId) -> Self {
        Self {
            type_id: new_type_id,
            kind: NodeKind::ConstructNewType { new_type_id },
            child_count: ChildCount::ONE,
        }
    }

    /// The empty list, map, or set of the given type.
    #[must_use]
    pub fn empty_list(list_type_id: TypeId) -> Self {
        Self::leaf(NodeKind::EmptyList, list_type_id)
    }

    #[must_use]
    pub fn empty_map(map_type_id: TypeId) -> Self {
        Self::leaf(NodeKind::EmptyMap, map_type_id)
    }

    #[must_use]
    pub fn empty_set(set_type_id: TypeId) -> Self {
        Self::leaf(NodeKind::EmptySet, set_type_id)
    }

    fn leaf(kind: NodeKind, type_id: TypeId) -> Self {
        Self {
            type_id,
            kind,
            child_count: ChildCount::NONE,
        }
    }

    /// A `map`, whose one child is the list. Its type is the list type of the results.
    #[must_use]
    pub fn map(function: FunctionReference<UnaryOperator>, result_list_type_id: TypeId) -> Self {
        Self {
            type_id: result_list_type_id,
            kind: NodeKind::Map { function },
            child_count: ChildCount::ONE,
        }
    }

    /// A `fold`, whose children are the initial value and the collection. Its type is the type of the initial value.
    #[must_use]
    pub fn fold(function: FunctionReference<BinaryOperator>, result_type_id: TypeId) -> Self {
        Self {
            type_id: result_type_id,
            kind: NodeKind::Fold { function },
            child_count: ChildCount::TWO,
        }
    }

    /// A field of a struct, whose one child is the instance.
    #[must_use]
    pub fn field_access(field_index: u16, field_type_id: TypeId) -> Self {
        Self {
            type_id: field_type_id,
            kind: NodeKind::FieldAccess { field_index },
            child_count: ChildCount::ONE,
        }
    }

    /// A `match`, with the scrutinee and one body per pattern as children. Every body has `type_id`.
    #[must_use]
    pub fn match_expression(patterns: Vec<MatchPattern>, type_id: TypeId) -> Self {
        let child_count: ChildCount = ChildCount::of_len(patterns.len() + 1);
        Self {
            type_id,
            kind: NodeKind::Match { patterns },
            child_count,
        }
    }

    /// A node of any kind. The kind-specific constructors say how many children a kind has; this one is for code
    /// that handles nodes by kind, and whose `child_count` is the one that the kind describes.
    #[must_use]
    pub fn new(type_id: TypeId, kind: NodeKind, child_count: ChildCount) -> Self {
        Self {
            type_id,
            kind,
            child_count,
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
    use carbide_types::{EnumDef, VariantDef};

    #[test]
    fn test_variable_spec_is_a_leaf_of_the_given_type() {
        let spec: NodeSpec = NodeSpec::variable("x", TypeId::F64);

        assert_eq!(spec.type_id, TypeId::F64);
        assert_eq!(spec.kind, NodeKind::Variable(VariableName::new("x")));
        assert_eq!(spec.child_count(), ChildCount::NONE);
    }

    #[test]
    fn test_operator_call_has_the_arity_of_the_operator() {
        assert_eq!(
            NodeSpec::operator_call(UnaryOperator::Not.into(), TypeId::BOOL).child_count(),
            ChildCount::ONE
        );
        assert_eq!(
            NodeSpec::operator_call(BinaryOperator::Add.into(), TypeId::F64).child_count(),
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

    #[test]
    fn test_control_flow_specs_have_the_children_that_their_kinds_describe() {
        let local_let: NodeSpec = NodeSpec::local_let("x", TypeId::BOOL);
        assert_eq!(local_let.type_id, TypeId::BOOL);
        assert_eq!(
            local_let.kind,
            NodeKind::LocalLet {
                variable_name: VariableName::new("x")
            }
        );
        assert_eq!(local_let.child_count(), ChildCount::TWO);

        let if_branch: NodeSpec = NodeSpec::if_branch(TypeId::F64);
        assert_eq!(if_branch.type_id, TypeId::F64);
        assert_eq!(if_branch.kind, NodeKind::IfBranch);
        assert_eq!(if_branch.child_count(), ChildCount::THREE);

        let patterns: Vec<MatchPattern> = vec![
            MatchPattern::Binding {
                variable_name: VariableName::new("first"),
                type_id: TypeId::F64,
            },
            MatchPattern::Binding {
                variable_name: VariableName::new("second"),
                type_id: TypeId::F64,
            },
        ];
        let match_expression: NodeSpec = NodeSpec::match_expression(patterns.clone(), TypeId::BOOL);
        assert_eq!(match_expression.type_id, TypeId::BOOL);
        assert_eq!(match_expression.kind, NodeKind::Match { patterns });
        assert_eq!(match_expression.child_count(), ChildCount::THREE);
    }

    #[test]
    fn test_a_spec_of_any_kind_keeps_what_it_is_given() {
        let spec: NodeSpec = NodeSpec::new(TypeId::BOOL, NodeKind::IfBranch, ChildCount::THREE);
        assert_eq!(spec, NodeSpec::if_branch(TypeId::BOOL));
    }

    #[test]
    fn test_collection_specs_have_the_children_that_their_kinds_describe() {
        let type_id: TypeId = TypeId::STRING;

        for (spec, kind) in [
            (NodeSpec::empty_list(type_id), NodeKind::EmptyList),
            (NodeSpec::empty_map(type_id), NodeKind::EmptyMap),
            (NodeSpec::empty_set(type_id), NodeKind::EmptySet),
        ] {
            assert_eq!(spec.type_id, type_id);
            assert_eq!(spec.kind, kind);
            assert_eq!(spec.child_count(), ChildCount::NONE);
        }

        let function: FunctionReference<UnaryOperator> = FunctionReference::Operator(UnaryOperator::Not);
        let map: NodeSpec = NodeSpec::map(function.clone(), type_id);
        assert_eq!(map.type_id, type_id);
        assert_eq!(map.kind, NodeKind::Map { function });
        assert_eq!(map.child_count(), ChildCount::ONE);

        let function: FunctionReference<BinaryOperator> = FunctionReference::Operator(BinaryOperator::Add);
        let fold: NodeSpec = NodeSpec::fold(function.clone(), type_id);
        assert_eq!(fold.type_id, type_id);
        assert_eq!(fold.kind, NodeKind::Fold { function });
        assert_eq!(fold.child_count(), ChildCount::TWO);
    }

    #[test]
    fn test_construction_and_field_access_specs_have_the_type_that_they_construct() {
        let type_id: TypeId = TypeId::STRING;
        let variant_index: VariantIndex = EnumDef::new("Status", vec![VariantDef::new("Ready", Vec::new())])
            .variant_index(&"Ready".into())
            .unwrap();

        let struct_spec: NodeSpec = NodeSpec::construct_struct(type_id, ChildCount::TWO);
        assert_eq!(struct_spec.type_id, type_id);
        assert_eq!(
            struct_spec.kind,
            NodeKind::ConstructStruct {
                struct_type_id: type_id
            }
        );
        assert_eq!(struct_spec.child_count(), ChildCount::TWO);

        let enum_spec: NodeSpec = NodeSpec::construct_enum(type_id, variant_index, ChildCount::NONE);
        assert_eq!(enum_spec.type_id, type_id);
        assert_eq!(
            enum_spec.kind,
            NodeKind::ConstructEnum {
                enum_type_id: type_id,
                variant_index
            }
        );
        assert_eq!(enum_spec.child_count(), ChildCount::NONE);

        let new_type_spec: NodeSpec = NodeSpec::construct_new_type(type_id);
        assert_eq!(new_type_spec.type_id, type_id);
        assert_eq!(new_type_spec.kind, NodeKind::ConstructNewType { new_type_id: type_id });
        assert_eq!(new_type_spec.child_count(), ChildCount::ONE);

        let field_spec: NodeSpec = NodeSpec::field_access(3, TypeId::F64);
        assert_eq!(field_spec.type_id, TypeId::F64);
        assert_eq!(field_spec.kind, NodeKind::FieldAccess { field_index: 3 });
        assert_eq!(field_spec.child_count(), ChildCount::ONE);
    }
}

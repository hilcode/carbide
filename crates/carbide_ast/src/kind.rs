use crate::builtin::{BinaryOperator, UnaryOperator};
use crate::callee::{Callee, FunctionReference};
use crate::literal::LiteralValue;
use crate::name::VariableName;
use crate::pattern::MatchPattern;
use carbide_types::{TypeId, VariantIndex};

/// What a node does. The children of a node are its operands, in the order described per kind.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    Literal(LiteralValue),
    /// A parameter, `let` variable, or pattern variable.
    Variable(VariableName),
    /// Children: the value, then the body in which `variable_name` is in scope.
    LocalLet {
        variable_name: VariableName,
    },
    /// Children: the condition, the consequent, and the alternative.
    IfBranch,
    /// A call of a function of the module, a host function, or a built-in function. Children: the arguments.
    Call {
        callee: Callee,
    },
    /// Children: one value per field, in declaration order.
    ConstructStruct {
        struct_type_id: TypeId,
    },
    /// Children: one value per payload type of the variant.
    ConstructEnum {
        enum_type_id: TypeId,
        variant_index: VariantIndex,
    },
    /// Children: the wrapped value.
    ConstructNewType {
        new_type_id: TypeId,
    },
    /// The empty list, map, or set. The node's type says which.
    EmptyList,
    EmptyMap,
    EmptySet,
    /// `(map function list)`. The child is the list. `function` is resolved statically, so there is no function value.
    Map {
        function: FunctionReference<UnaryOperator>,
    },
    /// `(fold function initial collection)`. The children are the initial value and the collection.
    Fold {
        function: FunctionReference<BinaryOperator>,
    },
    /// Children: the instance, which has a struct type.
    FieldAccess {
        field_index: u16,
    },
    /// `patterns` holds one pattern per arm. Children: the scrutinee, then one body per arm, in the order of
    /// `patterns`.
    Match {
        patterns: Vec<MatchPattern>,
    },
}

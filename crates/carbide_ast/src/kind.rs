use crate::callee::Callee;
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
    /// A call of a function of the module or of a built-in function. Children: the arguments.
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

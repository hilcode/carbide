use crate::callee::Callee;
use crate::literal::LiteralValue;
use crate::name::VariableName;
use crate::pattern::{ConstructorKind, MatchPattern};
use carbide_types::FieldIndex;

/// What a node does. The children of a node are its operands, in the order described per kind.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    Literal(LiteralValue),
    /// A parameter, `let` variable, or pattern variable.
    Variable(VariableName),
    /// Children: the arguments.
    Call(Callee),
    /// Children: the value, then the body, in which the variable is in scope.
    Let(VariableName),
    /// Children: the condition, the consequent, and the alternative.
    If,
    /// Builds a value of the node's type. Children: one for each field or payload value, in declaration order,
    /// or the wrapped value of a new-type.
    Construct(ConstructorKind),
    /// Children: the instance, which has a struct type.
    FieldAccess(FieldIndex),
    /// Holds one pattern for each arm. Children: the scrutinee, then the body of each arm, in the order of the
    /// patterns.
    Match(Vec<MatchPattern>),
}

use crate::callee::Callee;
use crate::literal::LiteralValue;
use crate::name::VariableName;

#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    Literal(LiteralValue),
    Variable(VariableName),
    Call { callee: Callee },
}

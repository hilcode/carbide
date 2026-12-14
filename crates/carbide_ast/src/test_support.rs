use crate::buffer::{AstBuffer, AstBuilder};
use crate::builtin::{BinaryOperator, Operator, UnaryOperator};
use crate::literal::LiteralValue;
use crate::node::NodeSpec;
use carbide_types::TypeId;

/// A nested description of an expression, which `build` turns into an `AstBuffer`.
#[derive(Debug, Clone)]
pub(crate) enum Expression {
    Literal(LiteralValue),
    Variable(&'static str, TypeId),
    Operator(Operator, TypeId, Vec<Expression>),
    Branch(TypeId, Box<[Expression; 3]>),
}

impl Expression {
    pub(crate) fn i32(number: i32) -> Self {
        Self::Literal(LiteralValue::I32(number))
    }

    pub(crate) fn f32(number: f32) -> Self {
        Self::Literal(LiteralValue::F32(number))
    }

    pub(crate) fn f64(number: f64) -> Self {
        Self::Literal(LiteralValue::F64(number))
    }

    pub(crate) fn boolean(truth: bool) -> Self {
        Self::Literal(LiteralValue::Bool(truth))
    }

    pub(crate) fn i32_variable(name: &'static str) -> Self {
        Self::Variable(name, TypeId::I32)
    }

    pub(crate) fn binary(operator: BinaryOperator, result_type: TypeId, left: Self, right: Self) -> Self {
        Self::Operator(Operator::Binary(operator), result_type, vec![left, right])
    }

    pub(crate) fn i32_binary(operator: BinaryOperator, left: Self, right: Self) -> Self {
        Self::binary(operator, TypeId::I32, left, right)
    }

    pub(crate) fn not(operand: Self) -> Self {
        Self::Operator(Operator::Unary(UnaryOperator::Not), TypeId::BOOL, vec![operand])
    }

    pub(crate) fn build(&self) -> AstBuffer {
        let mut builder: AstBuilder = AstBuilder::new();
        self.push_into(&mut builder);
        builder.finish().unwrap()
    }

    fn push_into(&self, builder: &mut AstBuilder) {
        let spec: NodeSpec = match self {
            Self::Literal(literal_value) => NodeSpec::literal(literal_value.clone()),
            Self::Variable(name, type_id) => NodeSpec::variable(*name, *type_id),
            Self::Operator(operator, type_id, operands) => {
                for operand in operands {
                    operand.push_into(builder);
                }
                NodeSpec::operator_call(*operator, *type_id)
            }
            Self::Branch(type_id, parts) => {
                for part in parts.iter() {
                    part.push_into(builder);
                }
                NodeSpec::if_branch(*type_id)
            }
        };
        builder.push(spec);
    }
}

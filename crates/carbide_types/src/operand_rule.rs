use crate::builtin::Builtin;
use crate::kind::PrimitiveType;

/// What a built-in function requires of its operands, which all have one type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperandRule {
    /// Numbers.
    Numeric,
    /// Numbers or characters.
    Ordered,
    /// Values of a primitive type.
    Primitive,
    /// `Bool`s.
    Boolean,
    /// Floats.
    Float,
}

impl OperandRule {
    #[must_use]
    pub const fn of(builtin: Builtin) -> Self {
        match builtin {
            Builtin::Add | Builtin::Subtract | Builtin::Multiply | Builtin::Divide | Builtin::Remainder => {
                Self::Numeric
            }
            Builtin::SquareRoot => Self::Float,
            Builtin::LessThan | Builtin::LessThanOrEqual | Builtin::GreaterThan | Builtin::GreaterThanOrEqual => {
                Self::Ordered
            }
            Builtin::Equal | Builtin::NotEqual => Self::Primitive,
            Builtin::And | Builtin::Or | Builtin::Xor | Builtin::Not => Self::Boolean,
        }
    }

    /// Whether operands of `primitive_type` meet this requirement.
    #[must_use]
    pub fn accepts(self, primitive_type: PrimitiveType) -> bool {
        match self {
            Self::Numeric => primitive_type.is_numeric(),
            Self::Ordered => primitive_type.is_numeric() || primitive_type == PrimitiveType::Char,
            Self::Primitive => true,
            Self::Boolean => primitive_type == PrimitiveType::Bool,
            Self::Float => primitive_type.is_float(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_each_rule_accepts_only_its_types() {
        let types: [PrimitiveType; 6] = [
            PrimitiveType::Void,
            PrimitiveType::Bool,
            PrimitiveType::I32,
            PrimitiveType::F64,
            PrimitiveType::Char,
            PrimitiveType::String,
        ];
        let cases: [(OperandRule, [bool; 6]); 5] = [
            (OperandRule::Numeric, [false, false, true, true, false, false]),
            (OperandRule::Ordered, [false, false, true, true, true, false]),
            (OperandRule::Primitive, [true; 6]),
            (OperandRule::Boolean, [false, true, false, false, false, false]),
            (OperandRule::Float, [false, false, false, true, false, false]),
        ];
        for (rule, expected) in cases {
            assert_eq!(
                types.map(|primitive_type: PrimitiveType| rule.accepts(primitive_type)),
                expected,
                "{rule:?}"
            );
        }
    }
}

use carbide_ast::{BinaryOperator, Operator, UnaryOperator};
use carbide_types::{PrimitiveType, TypeId};

/// What a unary operator requires of its operand, and therefore what it produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnaryRule {
    /// A `Bool`, producing a `Bool`.
    Boolean,
    /// A float, producing a float of that type.
    Float,
}

impl UnaryRule {
    const fn requirement(self) -> &'static str {
        match self {
            Self::Boolean => "one `Bool` operand",
            Self::Float => "one `Float32` or `Float64` operand",
        }
    }

    /// The type of the result when `operand_type_id` is acceptable, or `None` when it is not.
    fn result_type(self, operand_type_id: TypeId) -> Option<TypeId> {
        match self {
            Self::Boolean => (operand_type_id == TypeId::BOOL).then_some(TypeId::BOOL),
            Self::Float => is_float(operand_type_id).then_some(operand_type_id),
        }
    }
}

/// What a binary operator requires of its operands, and therefore what it produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BinaryRule {
    /// Two numbers of one type, producing a number of that type.
    SameNumeric,
    /// Two numbers or characters of one type, producing a `Bool`.
    SameOrdered,
    /// Two values of one primitive type, producing a `Bool`.
    SamePrimitive,
    /// Two `Bool`s, producing a `Bool`.
    Boolean,
}

impl BinaryRule {
    const fn requirement(self) -> &'static str {
        match self {
            Self::SameNumeric => "two operands of the same numeric type",
            Self::SameOrdered => "two operands of the same numeric or `Char` type",
            Self::SamePrimitive => "two operands of the same primitive type",
            Self::Boolean => "two `Bool` operands",
        }
    }

    /// The type of the result when the operands are acceptable, or `None` when they are not.
    fn result_type(self, left_type_id: TypeId, right_type_id: TypeId) -> Option<TypeId> {
        if left_type_id != right_type_id {
            return None;
        }
        match self {
            Self::SameNumeric => is_numeric(left_type_id).then_some(left_type_id),
            Self::SameOrdered => (is_numeric(left_type_id) || left_type_id == TypeId::CHAR).then_some(TypeId::BOOL),
            Self::SamePrimitive => PrimitiveType::from_type_id(left_type_id).map(|_: PrimitiveType| TypeId::BOOL),
            Self::Boolean => (left_type_id == TypeId::BOOL).then_some(TypeId::BOOL),
        }
    }
}

fn is_numeric(type_id: TypeId) -> bool {
    PrimitiveType::from_type_id(type_id).is_some_and(PrimitiveType::is_numeric)
}

fn is_float(type_id: TypeId) -> bool {
    PrimitiveType::from_type_id(type_id).is_some_and(PrimitiveType::is_float)
}

/// The types that the operators accept and produce.
pub(crate) struct Builtins;

impl Builtins {
    fn unary_rule(operator: UnaryOperator) -> UnaryRule {
        match operator {
            UnaryOperator::SquareRoot => UnaryRule::Float,
            UnaryOperator::Not => UnaryRule::Boolean,
        }
    }

    fn binary_rule(operator: BinaryOperator) -> BinaryRule {
        match operator {
            BinaryOperator::Add
            | BinaryOperator::Subtract
            | BinaryOperator::Multiply
            | BinaryOperator::Divide
            | BinaryOperator::Remainder => BinaryRule::SameNumeric,
            BinaryOperator::LessThan
            | BinaryOperator::LessThanOrEqual
            | BinaryOperator::GreaterThan
            | BinaryOperator::GreaterThanOrEqual => BinaryRule::SameOrdered,
            BinaryOperator::Equal | BinaryOperator::NotEqual => BinaryRule::SamePrimitive,
            BinaryOperator::And | BinaryOperator::Or | BinaryOperator::Xor => BinaryRule::Boolean,
        }
    }

    /// What `operator` needs of its operands, in words.
    pub(crate) fn requirement(operator: Operator) -> &'static str {
        match operator {
            Operator::Unary(operator) => Self::unary_rule(operator).requirement(),
            Operator::Binary(operator) => Self::binary_rule(operator).requirement(),
        }
    }

    /// The type that `operator` produces for operands of the given types. When the operands are not acceptable, for
    /// instance because there are too many or too few of them, describes what the operator needs instead.
    pub(crate) fn result_type(
        operator: impl Into<Operator>,
        operand_type_ids: &[TypeId],
    ) -> Result<TypeId, &'static str> {
        let operator: Operator = operator.into();
        let result_type_id: Option<TypeId> = match (operator, operand_type_ids) {
            (Operator::Unary(operator), &[operand]) => Self::unary_rule(operator).result_type(operand),
            (Operator::Binary(operator), &[left, right]) => Self::binary_rule(operator).result_type(left, right),
            _ => None,
        };
        result_type_id.ok_or_else(|| Self::requirement(operator))
    }
}

#[cfg(test)]
mod tests {
    use super::Builtins;
    use carbide_ast::{BinaryOperator, UnaryOperator};
    use carbide_types::{StructDef, TypeId, TypeRegistry};

    #[test]
    fn test_arithmetic_accepts_every_number_type_but_only_in_pairs_of_one_type() {
        let numbers: [TypeId; 12] = [
            TypeId::I8,
            TypeId::I16,
            TypeId::I32,
            TypeId::I64,
            TypeId::I128,
            TypeId::U8,
            TypeId::U16,
            TypeId::U32,
            TypeId::U64,
            TypeId::U128,
            TypeId::F32,
            TypeId::F64,
        ];
        for number in numbers {
            assert_eq!(
                Builtins::result_type(BinaryOperator::Add, &[number, number]),
                Ok(number)
            );
        }
        let requirement: &str = "two operands of the same numeric type";
        assert_eq!(Builtins::result_type(BinaryOperator::Add, &[]), Err(requirement));
        assert_eq!(
            Builtins::result_type(BinaryOperator::Add, &[TypeId::I32]),
            Err(requirement)
        );
        assert_eq!(
            Builtins::result_type(BinaryOperator::Add, &[TypeId::I32, TypeId::I64]),
            Err(requirement)
        );
        assert_eq!(
            Builtins::result_type(BinaryOperator::Add, &[TypeId::BOOL, TypeId::BOOL]),
            Err(requirement)
        );
        assert_eq!(
            Builtins::result_type(BinaryOperator::Add, &[TypeId::I32; 3]),
            Err(requirement)
        );
    }

    #[test]
    fn test_ordering_accepts_numbers_and_characters() {
        assert_eq!(
            Builtins::result_type(BinaryOperator::LessThan, &[TypeId::U8, TypeId::U8]),
            Ok(TypeId::BOOL)
        );
        assert_eq!(
            Builtins::result_type(BinaryOperator::GreaterThanOrEqual, &[TypeId::CHAR, TypeId::CHAR]),
            Ok(TypeId::BOOL)
        );
        assert!(Builtins::result_type(BinaryOperator::LessThan, &[TypeId::BOOL, TypeId::BOOL]).is_err());
        assert!(Builtins::result_type(BinaryOperator::LessThan, &[TypeId::STRING, TypeId::STRING]).is_err());
    }

    #[test]
    fn test_equality_accepts_primitives_but_not_user_types() {
        for primitive in [TypeId::UNIT, TypeId::BOOL, TypeId::STRING, TypeId::F32] {
            assert_eq!(
                Builtins::result_type(BinaryOperator::Equal, &[primitive, primitive]),
                Ok(TypeId::BOOL)
            );
        }
        let user_type: TypeId = TypeRegistry::new()
            .register_struct(StructDef::new("Point", Vec::new()))
            .unwrap();
        assert!(Builtins::result_type(BinaryOperator::NotEqual, &[user_type, user_type]).is_err());
        assert!(Builtins::result_type(BinaryOperator::Equal, &[TypeId::BOOL, TypeId::CHAR]).is_err());
    }

    #[test]
    fn test_boolean_operators() {
        assert_eq!(
            Builtins::result_type(BinaryOperator::And, &[TypeId::BOOL, TypeId::BOOL]),
            Ok(TypeId::BOOL)
        );
        assert_eq!(
            Builtins::result_type(BinaryOperator::Xor, &[TypeId::BOOL, TypeId::BOOL]),
            Ok(TypeId::BOOL)
        );
        assert_eq!(
            Builtins::result_type(UnaryOperator::Not, &[TypeId::BOOL]),
            Ok(TypeId::BOOL)
        );
        assert_eq!(
            Builtins::result_type(UnaryOperator::Not, &[TypeId::BOOL, TypeId::BOOL]),
            Err("one `Bool` operand")
        );
        assert_eq!(
            Builtins::result_type(BinaryOperator::Or, &[TypeId::I32, TypeId::I32]),
            Err("two `Bool` operands")
        );
    }

    #[test]
    fn test_square_root_accepts_floats_only() {
        assert_eq!(
            Builtins::result_type(UnaryOperator::SquareRoot, &[TypeId::F32]),
            Ok(TypeId::F32)
        );
        assert_eq!(
            Builtins::result_type(UnaryOperator::SquareRoot, &[TypeId::F64]),
            Ok(TypeId::F64)
        );
        let requirement: &str = "one `Float32` or `Float64` operand";
        assert_eq!(
            Builtins::result_type(UnaryOperator::SquareRoot, &[TypeId::I32]),
            Err(requirement)
        );
        assert_eq!(Builtins::result_type(UnaryOperator::SquareRoot, &[]), Err(requirement));
    }
}

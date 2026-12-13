use carbide_ast::Builtin;
use carbide_types::{PrimitiveType, TypeId};

/// What an operator requires of its operands, and therefore what it produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OperandRule {
    /// Two numbers of one type, producing a number of that type.
    SameNumeric,
    /// Two numbers or characters of one type, producing a `Bool`.
    SameOrdered,
    /// Two values of one primitive type, producing a `Bool`.
    SamePrimitive,
    /// Two `Bool`s, producing a `Bool`.
    BooleanPair,
    /// One `Bool`, producing a `Bool`.
    BooleanSingle,
    /// One float, producing a float of that type.
    FloatSingle,
}

impl OperandRule {
    const fn requirement(self) -> &'static str {
        match self {
            Self::SameNumeric => "two operands of the same numeric type",
            Self::SameOrdered => "two operands of the same numeric or `Char` type",
            Self::SamePrimitive => "two operands of the same primitive type",
            Self::BooleanPair => "two `Bool` operands",
            Self::BooleanSingle => "one `Bool` operand",
            Self::FloatSingle => "one `Float32` or `Float64` operand",
        }
    }

    /// The type of the result when `operand_type_ids` are acceptable, or `None` when they are not.
    fn result_type(self, operand_type_ids: &[TypeId]) -> Option<TypeId> {
        let accepted: bool = match self {
            Self::SameNumeric => Self::all_same(operand_type_ids, 2, is_numeric),
            Self::SameOrdered => Self::all_same(operand_type_ids, 2, |type_id: TypeId| {
                is_numeric(type_id) || type_id == TypeId::CHAR
            }),
            Self::SamePrimitive => Self::all_same(operand_type_ids, 2, |type_id: TypeId| {
                PrimitiveType::from_type_id(type_id).is_some()
            }),
            Self::BooleanPair => Self::all_same(operand_type_ids, 2, |type_id: TypeId| type_id == TypeId::BOOL),
            Self::BooleanSingle => Self::all_same(operand_type_ids, 1, |type_id: TypeId| type_id == TypeId::BOOL),
            Self::FloatSingle => Self::all_same(operand_type_ids, 1, is_float),
        };
        accepted.then(|| self.produced_type(operand_type_ids[0]))
    }

    fn produced_type(self, operand_type_id: TypeId) -> TypeId {
        match self {
            Self::SameNumeric | Self::FloatSingle => operand_type_id,
            Self::SameOrdered | Self::SamePrimitive => TypeId::BOOL,
            Self::BooleanPair | Self::BooleanSingle => TypeId::BOOL,
        }
    }

    fn all_same(operand_type_ids: &[TypeId], count: usize, acceptable: impl Fn(TypeId) -> bool) -> bool {
        operand_type_ids.len() == count
            && operand_type_ids
                .iter()
                .all(|&type_id: &TypeId| type_id == operand_type_ids[0])
            && acceptable(operand_type_ids[0])
    }
}

fn is_numeric(type_id: TypeId) -> bool {
    PrimitiveType::from_type_id(type_id).is_some_and(PrimitiveType::is_numeric)
}

fn is_float(type_id: TypeId) -> bool {
    PrimitiveType::from_type_id(type_id).is_some_and(PrimitiveType::is_float)
}

/// The types that the built-in functions accept and produce.
pub(crate) struct Builtins;

impl Builtins {
    fn rule(builtin: Builtin) -> OperandRule {
        match builtin {
            Builtin::Add | Builtin::Subtract | Builtin::Multiply | Builtin::Divide | Builtin::Remainder => {
                OperandRule::SameNumeric
            }
            Builtin::SquareRoot => OperandRule::FloatSingle,
            Builtin::LessThan | Builtin::LessThanOrEqual | Builtin::GreaterThan | Builtin::GreaterThanOrEqual => {
                OperandRule::SameOrdered
            }
            Builtin::Equal | Builtin::NotEqual => OperandRule::SamePrimitive,
            Builtin::And | Builtin::Or | Builtin::Xor => OperandRule::BooleanPair,
            Builtin::Not => OperandRule::BooleanSingle,
        }
    }

    /// The type that `builtin` produces for operands of the given types. When the operands are not acceptable,
    /// describes what the function needs instead.
    pub(crate) fn result_type(builtin: Builtin, operand_type_ids: &[TypeId]) -> Result<TypeId, &'static str> {
        let rule: OperandRule = Self::rule(builtin);
        rule.result_type(operand_type_ids).ok_or(rule.requirement())
    }
}

#[cfg(test)]
mod tests {
    use super::Builtins;
    use carbide_ast::Builtin;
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
            assert_eq!(Builtins::result_type(Builtin::Add, &[number, number]), Ok(number));
        }
        let requirement: &str = "two operands of the same numeric type";
        assert_eq!(Builtins::result_type(Builtin::Add, &[]), Err(requirement));
        assert_eq!(Builtins::result_type(Builtin::Add, &[TypeId::I32]), Err(requirement));
        assert_eq!(
            Builtins::result_type(Builtin::Add, &[TypeId::I32, TypeId::I64]),
            Err(requirement)
        );
        assert_eq!(
            Builtins::result_type(Builtin::Add, &[TypeId::BOOL, TypeId::BOOL]),
            Err(requirement)
        );
        assert_eq!(Builtins::result_type(Builtin::Add, &[TypeId::I32; 3]), Err(requirement));
    }

    #[test]
    fn test_ordering_accepts_numbers_and_characters() {
        assert_eq!(
            Builtins::result_type(Builtin::LessThan, &[TypeId::U8, TypeId::U8]),
            Ok(TypeId::BOOL)
        );
        assert_eq!(
            Builtins::result_type(Builtin::GreaterThanOrEqual, &[TypeId::CHAR, TypeId::CHAR]),
            Ok(TypeId::BOOL)
        );
        assert!(Builtins::result_type(Builtin::LessThan, &[TypeId::BOOL, TypeId::BOOL]).is_err());
        assert!(Builtins::result_type(Builtin::LessThan, &[TypeId::STRING, TypeId::STRING]).is_err());
    }

    #[test]
    fn test_equality_accepts_primitives_but_not_user_types() {
        for primitive in [TypeId::UNIT, TypeId::BOOL, TypeId::STRING, TypeId::F32] {
            assert_eq!(
                Builtins::result_type(Builtin::Equal, &[primitive, primitive]),
                Ok(TypeId::BOOL)
            );
        }
        let user_type: TypeId = TypeRegistry::new()
            .register_struct(StructDef::new("Point", Vec::new()))
            .unwrap();
        assert!(Builtins::result_type(Builtin::NotEqual, &[user_type, user_type]).is_err());
        assert!(Builtins::result_type(Builtin::Equal, &[TypeId::BOOL, TypeId::CHAR]).is_err());
    }

    #[test]
    fn test_boolean_operators() {
        assert_eq!(
            Builtins::result_type(Builtin::And, &[TypeId::BOOL, TypeId::BOOL]),
            Ok(TypeId::BOOL)
        );
        assert_eq!(
            Builtins::result_type(Builtin::Xor, &[TypeId::BOOL, TypeId::BOOL]),
            Ok(TypeId::BOOL)
        );
        assert_eq!(Builtins::result_type(Builtin::Not, &[TypeId::BOOL]), Ok(TypeId::BOOL));
        assert_eq!(
            Builtins::result_type(Builtin::Not, &[TypeId::BOOL, TypeId::BOOL]),
            Err("one `Bool` operand")
        );
        assert_eq!(
            Builtins::result_type(Builtin::Or, &[TypeId::I32, TypeId::I32]),
            Err("two `Bool` operands")
        );
    }

    #[test]
    fn test_square_root_accepts_floats_only() {
        assert_eq!(
            Builtins::result_type(Builtin::SquareRoot, &[TypeId::F32]),
            Ok(TypeId::F32)
        );
        assert_eq!(
            Builtins::result_type(Builtin::SquareRoot, &[TypeId::F64]),
            Ok(TypeId::F64)
        );
        let requirement: &str = "one `Float32` or `Float64` operand";
        assert_eq!(
            Builtins::result_type(Builtin::SquareRoot, &[TypeId::I32]),
            Err(requirement)
        );
        assert_eq!(Builtins::result_type(Builtin::SquareRoot, &[]), Err(requirement));
    }
}

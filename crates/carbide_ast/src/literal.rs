use carbide_types::{PrimitiveType, SmolStr, TypeId};

/// A literal of a primitive type. Floats compare as IEEE 754 floats, so a NaN literal is not equal to itself,
/// and so neither is a buffer that contains one. That is intended.
#[derive(Debug, Clone, PartialEq)]
pub enum LiteralValue {
    Unit,
    Bool(bool),
    I8(i8),
    I16(i16),
    I32(i32),
    I64(i64),
    I128(i128),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    U128(u128),
    F32(f32),
    F64(f64),
    Char(char),
    String(SmolStr),
}

/// The literal of a numeric type `$type_id` that stands for the number `$integer` (an integer type) or `$float` (a
/// float type); `None` for a type that is not numeric.
macro_rules! number_literal {
    ($type_id:expr, $integer:literal, $float:literal) => {
        match $type_id {
            TypeId::I8 => Some(Self::I8($integer)),
            TypeId::I16 => Some(Self::I16($integer)),
            TypeId::I32 => Some(Self::I32($integer)),
            TypeId::I64 => Some(Self::I64($integer)),
            TypeId::I128 => Some(Self::I128($integer)),
            TypeId::U8 => Some(Self::U8($integer)),
            TypeId::U16 => Some(Self::U16($integer)),
            TypeId::U32 => Some(Self::U32($integer)),
            TypeId::U64 => Some(Self::U64($integer)),
            TypeId::U128 => Some(Self::U128($integer)),
            TypeId::F32 => Some(Self::F32($float)),
            TypeId::F64 => Some(Self::F64($float)),
            _ => None,
        }
    };
}

impl LiteralValue {
    #[must_use]
    pub fn primitive_type(&self) -> PrimitiveType {
        match self {
            Self::Unit => PrimitiveType::Unit,
            Self::Bool(_) => PrimitiveType::Bool,
            Self::I8(_) => PrimitiveType::I8,
            Self::I16(_) => PrimitiveType::I16,
            Self::I32(_) => PrimitiveType::I32,
            Self::I64(_) => PrimitiveType::I64,
            Self::I128(_) => PrimitiveType::I128,
            Self::U8(_) => PrimitiveType::U8,
            Self::U16(_) => PrimitiveType::U16,
            Self::U32(_) => PrimitiveType::U32,
            Self::U64(_) => PrimitiveType::U64,
            Self::U128(_) => PrimitiveType::U128,
            Self::F32(_) => PrimitiveType::F32,
            Self::F64(_) => PrimitiveType::F64,
            Self::Char(_) => PrimitiveType::Char,
            Self::String(_) => PrimitiveType::String,
        }
    }

    #[must_use]
    pub fn type_id(&self) -> TypeId {
        self.primitive_type().type_id()
    }

    /// The zero of the numeric type `type_id`, if it is one.
    #[must_use]
    pub fn zero(type_id: TypeId) -> Option<Self> {
        number_literal!(type_id, 0, 0.0)
    }

    /// The one of the numeric type `type_id`, if it is one.
    #[must_use]
    pub fn one(type_id: TypeId) -> Option<Self> {
        number_literal!(type_id, 1, 1.0)
    }

    /// Whether this is the number zero of some numeric type. A float zero is zero whatever its sign.
    #[must_use]
    pub fn is_zero(&self) -> bool {
        Self::zero(self.type_id()).is_some_and(|zero: Self| *self == zero)
    }

    /// Whether this is the number one of some numeric type.
    #[must_use]
    pub fn is_one(&self) -> bool {
        Self::one(self.type_id()).is_some_and(|one: Self| *self == one)
    }

    /// The truth value, if this is a `Bool`.
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(truth) => Some(*truth),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::LiteralValue;
    use carbide_types::SmolStr;
    use carbide_types::TypeId;

    #[test]
    fn test_literal_value_type_ids() {
        let literals: Vec<(LiteralValue, TypeId)> = vec![
            (LiteralValue::Unit, TypeId::UNIT),
            (LiteralValue::Bool(true), TypeId::BOOL),
            (LiteralValue::I8(-8), TypeId::I8),
            (LiteralValue::I16(-16), TypeId::I16),
            (LiteralValue::I32(-32), TypeId::I32),
            (LiteralValue::I64(-64), TypeId::I64),
            (LiteralValue::I128(-128), TypeId::I128),
            (LiteralValue::U8(8), TypeId::U8),
            (LiteralValue::U16(16), TypeId::U16),
            (LiteralValue::U32(32), TypeId::U32),
            (LiteralValue::U64(64), TypeId::U64),
            (LiteralValue::U128(128), TypeId::U128),
            (LiteralValue::F32(2.5), TypeId::F32),
            (LiteralValue::F64(1.25), TypeId::F64),
            (LiteralValue::Char('a'), TypeId::CHAR),
            (LiteralValue::String(SmolStr::new("hello")), TypeId::STRING),
        ];

        for (literal_value, expected_type_id) in literals {
            assert_eq!(literal_value.type_id(), expected_type_id);
        }
    }

    #[test]
    fn test_zero_and_one() {
        assert_eq!(LiteralValue::zero(TypeId::I32), Some(LiteralValue::I32(0)));
        assert_eq!(LiteralValue::zero(TypeId::F64), Some(LiteralValue::F64(0.0)));
        assert_eq!(LiteralValue::zero(TypeId::BOOL), None);
        let numbers: [(TypeId, LiteralValue, LiteralValue); 12] = [
            (TypeId::I8, LiteralValue::I8(0), LiteralValue::I8(1)),
            (TypeId::I16, LiteralValue::I16(0), LiteralValue::I16(1)),
            (TypeId::I32, LiteralValue::I32(0), LiteralValue::I32(1)),
            (TypeId::I64, LiteralValue::I64(0), LiteralValue::I64(1)),
            (TypeId::I128, LiteralValue::I128(0), LiteralValue::I128(1)),
            (TypeId::U8, LiteralValue::U8(0), LiteralValue::U8(1)),
            (TypeId::U16, LiteralValue::U16(0), LiteralValue::U16(1)),
            (TypeId::U32, LiteralValue::U32(0), LiteralValue::U32(1)),
            (TypeId::U64, LiteralValue::U64(0), LiteralValue::U64(1)),
            (TypeId::U128, LiteralValue::U128(0), LiteralValue::U128(1)),
            (TypeId::F32, LiteralValue::F32(0.0), LiteralValue::F32(1.0)),
            (TypeId::F64, LiteralValue::F64(0.0), LiteralValue::F64(1.0)),
        ];
        for (type_id, zero, one) in numbers {
            assert_eq!(LiteralValue::zero(type_id), Some(zero.clone()));
            assert_eq!(LiteralValue::one(type_id), Some(one.clone()));
            assert!(zero.is_zero() && !zero.is_one());
            assert!(one.is_one() && !one.is_zero());
        }
        assert_eq!(LiteralValue::one(TypeId::U64), Some(LiteralValue::U64(1)));
        assert_eq!(LiteralValue::one(TypeId::F32), Some(LiteralValue::F32(1.0)));
        assert_eq!(LiteralValue::one(TypeId::STRING), None);
        assert!(LiteralValue::U8(0).is_zero());
        assert!(LiteralValue::F32(-0.0).is_zero());
        assert!(!LiteralValue::I64(1).is_zero());
        assert!(!LiteralValue::Bool(false).is_zero());
        assert!(!LiteralValue::Unit.is_zero());
        assert!(LiteralValue::I128(1).is_one());
        assert!(LiteralValue::F64(1.0).is_one());
        assert!(!LiteralValue::U32(0).is_one());
        assert!(!LiteralValue::Char('1').is_one());
    }

    #[test]
    fn test_as_bool() {
        assert_eq!(LiteralValue::Bool(true).as_bool(), Some(true));
        assert_eq!(LiteralValue::I8(1).as_bool(), None);
    }
}

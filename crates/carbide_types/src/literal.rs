use crate::kind::PrimitiveType;
use crate::type_id::TypeId;
use smol_str::SmolStr;

/// A literal of a primitive type. Floats compare as IEEE 754 floats, so a NaN literal is not equal to itself,
/// and so neither is anything that contains one. That is intended.
#[derive(Debug, Clone, PartialEq)]
pub enum LiteralValue {
    Void,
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

impl LiteralValue {
    #[must_use]
    pub const fn primitive_type(&self) -> PrimitiveType {
        match self {
            Self::Void => PrimitiveType::Void,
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
    pub const fn type_id(&self) -> TypeId {
        self.primitive_type().type_id()
    }
}

#[cfg(test)]
mod tests {
    use super::LiteralValue;
    use crate::type_id::TypeId;
    use smol_str::SmolStr;

    #[test]
    fn test_literal_value_type_ids() {
        let literals: Vec<(LiteralValue, TypeId)> = vec![
            (LiteralValue::Void, TypeId::VOID),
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
}

use crate::error::GpError;
use crate::random_source::RandomSource;
use carbide_ast::LiteralValue;
use carbide_types::TypeId;
use std::ops::RangeInclusive;

/// The ranges from which ephemeral random constants are drawn. Integer constants of a type that cannot hold a
/// number of the range are clamped to the values of that type.
#[derive(Debug, Clone, PartialEq)]
pub struct ConstantRanges {
    float: RangeInclusive<f64>,
    integer: RangeInclusive<i64>,
}

impl Default for ConstantRanges {
    fn default() -> Self {
        Self {
            float: -10.0..=10.0,
            integer: -10..=10,
        }
    }
}

impl ConstantRanges {
    /// Fails when a range is empty, or when the float range is not finite.
    pub fn new(float: RangeInclusive<f64>, integer: RangeInclusive<i64>) -> Result<Self, GpError> {
        let float_is_valid: bool = float.start().is_finite() && float.end().is_finite() && float.start() <= float.end();
        if float_is_valid && integer.start() <= integer.end() {
            Ok(Self { float, integer })
        } else {
            Err(GpError::InvalidConstantRange)
        }
    }

    /// Whether constants of the type are drawn at all: they are for the numeric types and `Bool`.
    #[must_use]
    pub fn covers(type_id: TypeId) -> bool {
        type_id == TypeId::BOOL || LiteralValue::zero(type_id).is_some()
    }

    /// A random constant of the type, or `None` for a type that has none.
    pub fn sample(&self, type_id: TypeId, random: &mut RandomSource) -> Option<LiteralValue> {
        match type_id {
            TypeId::BOOL => Some(LiteralValue::Bool(random.chance(0.5))),
            TypeId::F32 => Some(LiteralValue::F32(random.float_in(&self.float) as f32)),
            TypeId::F64 => Some(LiteralValue::F64(random.float_in(&self.float))),
            _ => {
                let number: i64 = random.integer_in(&self.integer);
                Self::integer_literal(type_id, number)
            }
        }
    }

    /// The literal of an integer type that holds `number`, or the nearest number that it can hold.
    fn integer_literal(type_id: TypeId, number: i64) -> Option<LiteralValue> {
        match type_id {
            TypeId::I8 => Some(LiteralValue::I8(
                number.clamp(i64::from(i8::MIN), i64::from(i8::MAX)) as i8
            )),
            TypeId::I16 => Some(LiteralValue::I16(
                number.clamp(i64::from(i16::MIN), i64::from(i16::MAX)) as i16,
            )),
            TypeId::I32 => Some(LiteralValue::I32(
                number.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32,
            )),
            TypeId::I64 => Some(LiteralValue::I64(number)),
            TypeId::I128 => Some(LiteralValue::I128(i128::from(number))),
            TypeId::U8 => Some(LiteralValue::U8(number.clamp(0, i64::from(u8::MAX)) as u8)),
            TypeId::U16 => Some(LiteralValue::U16(number.clamp(0, i64::from(u16::MAX)) as u16)),
            TypeId::U32 => Some(LiteralValue::U32(number.clamp(0, i64::from(u32::MAX)) as u32)),
            TypeId::U64 => Some(LiteralValue::U64(number.max(0) as u64)),
            TypeId::U128 => Some(LiteralValue::U128(number.max(0) as u128)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ConstantRanges;
    use crate::error::GpError;
    use crate::random_source::RandomSource;
    use carbide_ast::LiteralValue;
    use carbide_types::{PrimitiveType, StructDef, TypeId, TypeRegistry};

    #[test]
    #[allow(clippy::reversed_empty_ranges)] // The range is empty on purpose.
    fn test_invalid_ranges_are_rejected() {
        assert_eq!(
            ConstantRanges::new(1.0..=0.0, 0..=1),
            Err(GpError::InvalidConstantRange)
        );
        assert_eq!(
            ConstantRanges::new(0.0..=1.0, 1..=0),
            Err(GpError::InvalidConstantRange)
        );
        assert_eq!(
            ConstantRanges::new(0.0..=f64::INFINITY, 0..=1),
            Err(GpError::InvalidConstantRange)
        );
        assert_eq!(
            ConstantRanges::new(f64::NAN..=1.0, 0..=1),
            Err(GpError::InvalidConstantRange)
        );
        assert!(ConstantRanges::new(2.0..=2.0, 5..=5).is_ok());
    }

    #[test]
    fn test_which_types_have_constants() {
        for primitive in PrimitiveType::ALL {
            let expected: bool = primitive.is_numeric() || primitive == PrimitiveType::Bool;
            assert_eq!(ConstantRanges::covers(primitive.type_id()), expected, "{primitive:?}");
        }
        let registry: TypeRegistry = TypeRegistry::new();
        let defined: TypeId = registry.register_struct(StructDef::new("Point", Vec::new())).unwrap();
        assert!(!ConstantRanges::covers(defined));
    }

    #[test]
    fn test_every_numeric_type_gets_a_constant_of_its_own_type() {
        let ranges: ConstantRanges = ConstantRanges::default();
        let mut random: RandomSource = RandomSource::new(7);
        for primitive in PrimitiveType::ALL {
            let sample: Option<LiteralValue> = ranges.sample(primitive.type_id(), &mut random);
            if ConstantRanges::covers(primitive.type_id()) {
                assert_eq!(sample.unwrap().type_id(), primitive.type_id(), "{primitive:?}");
            } else {
                assert_eq!(sample, None, "{primitive:?}");
            }
        }
    }

    #[test]
    fn test_constants_stay_in_their_ranges() {
        let ranges: ConstantRanges = ConstantRanges::new(0.5..=0.75, 3..=4).unwrap();
        let mut random: RandomSource = RandomSource::new(8);
        for _ in 0..50 {
            let float: Option<LiteralValue> = ranges.sample(TypeId::F64, &mut random);
            assert!(matches!(float, Some(LiteralValue::F64(number)) if (0.5..=0.75).contains(&number)));
            let integer: Option<LiteralValue> = ranges.sample(TypeId::I32, &mut random);
            assert!(matches!(integer, Some(LiteralValue::I32(number)) if (3..=4).contains(&number)));
        }
    }

    #[test]
    fn test_integers_are_clamped_to_the_type() {
        let ranges: ConstantRanges = ConstantRanges::new(0.0..=1.0, -1000..=-500).unwrap();
        let mut random: RandomSource = RandomSource::new(9);
        assert_eq!(ranges.sample(TypeId::U8, &mut random), Some(LiteralValue::U8(0)));
        assert_eq!(ranges.sample(TypeId::U16, &mut random), Some(LiteralValue::U16(0)));
        assert_eq!(ranges.sample(TypeId::U32, &mut random), Some(LiteralValue::U32(0)));
        assert_eq!(ranges.sample(TypeId::U64, &mut random), Some(LiteralValue::U64(0)));
        assert_eq!(ranges.sample(TypeId::U128, &mut random), Some(LiteralValue::U128(0)));
        assert_eq!(ranges.sample(TypeId::I8, &mut random), Some(LiteralValue::I8(i8::MIN)));
        let small: Option<LiteralValue> = ranges.sample(TypeId::I16, &mut random);
        assert!(matches!(small, Some(LiteralValue::I16(number)) if (-1000..=-500).contains(&number)));
        let big: ConstantRanges = ConstantRanges::new(0.0..=1.0, 100_000..=100_001).unwrap();
        assert_eq!(big.sample(TypeId::I8, &mut random), Some(LiteralValue::I8(i8::MAX)));
        assert_eq!(big.sample(TypeId::I16, &mut random), Some(LiteralValue::I16(i16::MAX)));
        assert!(matches!(
            big.sample(TypeId::I64, &mut random),
            Some(LiteralValue::I64(_))
        ));
        assert!(matches!(
            big.sample(TypeId::I128, &mut random),
            Some(LiteralValue::I128(_))
        ));
        assert!(matches!(
            big.sample(TypeId::U8, &mut random),
            Some(LiteralValue::U8(255))
        ));
    }
}

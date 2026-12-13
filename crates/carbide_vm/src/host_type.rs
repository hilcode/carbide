use crate::value::Value;
use crate::value_kind::ValueKind;
use std::fmt::{Display, Formatter, Result as FmtResult};

/// The type that a program declares for an argument or a result of a host function, as precisely as the VM can tell
/// values apart: the width of numbers. Only primitive types, and new-types of them, can cross to the host, because
/// the VM cannot check the contents of structs, enums, and collections; the checker refuses the others. New-types
/// have the type that they wrap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostType {
    Unit,
    Bool,
    Int8,
    Int16,
    Int32,
    Int64,
    Int128,
    Word8,
    Word16,
    Word32,
    Word64,
    Word128,
    Float32,
    Float64,
    Char,
    String,
}

impl HostType {
    /// The kind of the values of this type.
    #[must_use]
    pub const fn kind(self) -> ValueKind {
        match self {
            Self::Unit => ValueKind::Unit,
            Self::Bool => ValueKind::Bool,
            Self::Int8 | Self::Int16 | Self::Int32 | Self::Int64 => ValueKind::Int,
            Self::Int128 => ValueKind::Int128,
            Self::Word8 | Self::Word16 | Self::Word32 | Self::Word64 => ValueKind::UInt,
            Self::Word128 => ValueKind::UInt128,
            Self::Float32 | Self::Float64 => ValueKind::Float,
            Self::Char => ValueKind::Char,
            Self::String => ValueKind::String,
        }
    }

    /// Whether `value` is a value of this type: it has the right kind, and a number is within the range of its width.
    /// A `Float32` is stored widened to `f64`, so it must survive the trip back to `f32`.
    #[must_use]
    pub fn accepts(self, value: &Value) -> bool {
        match (self, value) {
            (Self::Int8, Value::Int(number)) => i8::try_from(*number).is_ok(),
            (Self::Int16, Value::Int(number)) => i16::try_from(*number).is_ok(),
            (Self::Int32, Value::Int(number)) => i32::try_from(*number).is_ok(),
            (Self::Word8, Value::UInt(number)) => u8::try_from(*number).is_ok(),
            (Self::Word16, Value::UInt(number)) => u16::try_from(*number).is_ok(),
            (Self::Word32, Value::UInt(number)) => u32::try_from(*number).is_ok(),
            #[allow(clippy::cast_possible_truncation)]
            (Self::Float32, Value::Float(number)) => number.is_nan() || f64::from(*number as f32) == *number,
            _ => self.kind() == ValueKind::of(value),
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unit => "unit",
            Self::Bool => "Bool",
            Self::Int8 => "Int8",
            Self::Int16 => "Int16",
            Self::Int32 => "Int32",
            Self::Int64 => "Int64",
            Self::Int128 => "Int128",
            Self::Word8 => "Word8",
            Self::Word16 => "Word16",
            Self::Word32 => "Word32",
            Self::Word64 => "Word64",
            Self::Word128 => "Word128",
            Self::Float32 => "Float32",
            Self::Float64 => "Float64",
            Self::Char => "Char",
            Self::String => "String",
        }
    }
}

impl Display for HostType {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::HostType;
    use crate::value::Value;
    use crate::value_kind::ValueKind;

    #[test]
    fn test_kinds() {
        assert_eq!(HostType::Int8.kind(), ValueKind::Int);
        assert_eq!(HostType::Int64.kind(), ValueKind::Int);
        assert_eq!(HostType::Int128.kind(), ValueKind::Int128);
        assert_eq!(HostType::Word32.kind(), ValueKind::UInt);
        assert_eq!(HostType::Word128.kind(), ValueKind::UInt128);
        assert_eq!(HostType::Float32.kind(), ValueKind::Float);
        assert_eq!(HostType::Unit.kind(), ValueKind::Unit);
        assert_eq!(HostType::String.kind(), ValueKind::String);
    }

    #[test]
    fn test_every_type_has_a_kind_and_a_name() {
        let cases: [(HostType, ValueKind, &str); 16] = [
            (HostType::Unit, ValueKind::Unit, "unit"),
            (HostType::Bool, ValueKind::Bool, "Bool"),
            (HostType::Int8, ValueKind::Int, "Int8"),
            (HostType::Int16, ValueKind::Int, "Int16"),
            (HostType::Int32, ValueKind::Int, "Int32"),
            (HostType::Int64, ValueKind::Int, "Int64"),
            (HostType::Int128, ValueKind::Int128, "Int128"),
            (HostType::Word8, ValueKind::UInt, "Word8"),
            (HostType::Word16, ValueKind::UInt, "Word16"),
            (HostType::Word32, ValueKind::UInt, "Word32"),
            (HostType::Word64, ValueKind::UInt, "Word64"),
            (HostType::Word128, ValueKind::UInt128, "Word128"),
            (HostType::Float32, ValueKind::Float, "Float32"),
            (HostType::Float64, ValueKind::Float, "Float64"),
            (HostType::Char, ValueKind::Char, "Char"),
            (HostType::String, ValueKind::String, "String"),
        ];
        for (host_type, kind, name) in cases {
            assert_eq!(host_type.kind(), kind);
            assert_eq!(host_type.as_str(), name);
            assert_eq!(host_type.to_string(), name);
        }
    }

    #[test]
    fn test_signed_numbers_are_checked_against_their_width() {
        let cases: [(HostType, i64, i64); 4] = [
            (HostType::Int8, i64::from(i8::MIN), i64::from(i8::MAX)),
            (HostType::Int16, i64::from(i16::MIN), i64::from(i16::MAX)),
            (HostType::Int32, i64::from(i32::MIN), i64::from(i32::MAX)),
            (HostType::Int64, i64::MIN, i64::MAX),
        ];
        for (host_type, minimum, maximum) in cases {
            assert!(host_type.accepts(&Value::Int(minimum)));
            assert!(host_type.accepts(&Value::Int(0)));
            assert!(host_type.accepts(&Value::Int(maximum)));
            if maximum < i64::MAX {
                assert!(!host_type.accepts(&Value::Int(maximum + 1)));
                assert!(!host_type.accepts(&Value::Int(minimum - 1)));
            }
        }
    }

    #[test]
    fn test_unsigned_numbers_are_checked_against_their_width() {
        let cases: [(HostType, u64); 4] = [
            (HostType::Word8, u64::from(u8::MAX)),
            (HostType::Word16, u64::from(u16::MAX)),
            (HostType::Word32, u64::from(u32::MAX)),
            (HostType::Word64, u64::MAX),
        ];
        for (host_type, maximum) in cases {
            assert!(host_type.accepts(&Value::UInt(0)));
            assert!(host_type.accepts(&Value::UInt(maximum)));
            if maximum < u64::MAX {
                assert!(!host_type.accepts(&Value::UInt(maximum + 1)));
            }
        }
    }

    #[test]
    fn test_floats() {
        assert!(HostType::Float64.accepts(&Value::Float(0.1)));
        assert!(HostType::Float32.accepts(&Value::Float(0.5)));
        assert!(HostType::Float32.accepts(&Value::Float(f64::from(0.1_f32))));
        assert!(HostType::Float32.accepts(&Value::Float(f64::NAN)));
        assert!(HostType::Float32.accepts(&Value::Float(f64::INFINITY)));
        assert!(!HostType::Float32.accepts(&Value::Float(0.1)));
        assert!(!HostType::Float32.accepts(&Value::Float(1e300)));
    }

    #[test]
    fn test_other_types_are_checked_by_kind() {
        assert!(HostType::Unit.accepts(&Value::Unit));
        assert!(HostType::Bool.accepts(&Value::Bool(true)));
        assert!(HostType::Int128.accepts(&Value::Int128(i128::MIN)));
        assert!(HostType::Word128.accepts(&Value::UInt128(u128::MAX)));
        assert!(!HostType::Int32.accepts(&Value::UInt(1)));
        assert!(!HostType::Float64.accepts(&Value::Int(1)));
        assert!(!HostType::Bool.accepts(&Value::Unit));
    }
}

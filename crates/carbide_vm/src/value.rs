use carbide_types::VariantIndex;
use smol_str::SmolStr;
use std::sync::Arc;

/// A value on the operand stack.
///
/// Integers of every width up to 64 bits share one variant per signedness; the instruction that operates on them
/// knows the width. A `Float32` is stored widened to `f64`. New-types are stored as the value that they wrap.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Unit,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Int128(i128),
    UInt128(u128),
    Float(f64),
    Char(char),
    String(SmolStr),
    /// The fields of a struct or tuple, in declaration order.
    Struct(Arc<[Value]>),
    Enum {
        variant_index: VariantIndex,
        payload: Arc<[Value]>,
    },
}

impl Value {
    /// The fields of a struct, or the payload of an enum value.
    ///
    /// # Panics
    /// Panics for any other value, which the checker rules out.
    pub(crate) fn fields(&self) -> &[Value] {
        match self {
            Self::Struct(fields) => fields,
            Self::Enum { payload, .. } => payload,
            other => panic!("expected a struct or enum value, found {other:?}"),
        }
    }

    /// # Panics
    /// Panics for a value that is not an enum value, which the checker rules out.
    pub(crate) fn variant_index(&self) -> VariantIndex {
        match self {
            Self::Enum { variant_index, .. } => *variant_index,
            other => panic!("expected an enum value, found {other:?}"),
        }
    }

    /// # Panics
    /// Panics for a value that is not a `Bool`, which the checker rules out.
    pub(crate) fn expect_bool(&self) -> bool {
        match self {
            Self::Bool(value) => *value,
            other => panic!("expected a Bool, found {other:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Value;
    use carbide_types::VariantIndex;
    use std::sync::Arc;

    fn struct_value(fields: Vec<Value>) -> Value {
        Value::Struct(fields.into())
    }

    #[test]
    fn test_fields_of_struct_with_zero_one_and_many_fields() {
        assert!(struct_value(vec![]).fields().is_empty());
        assert_eq!(struct_value(vec![Value::Int(1)]).fields(), &[Value::Int(1)]);
        let many: Value = struct_value(vec![Value::Int(1), Value::Bool(true)]);
        assert_eq!(many.fields(), &[Value::Int(1), Value::Bool(true)]);
    }

    #[test]
    fn test_fields_and_variant_index_of_enum() {
        let payload: Arc<[Value]> = vec![Value::Float(2.5)].into();
        let value: Value = Value::Enum {
            variant_index: VariantIndex::for_test(3),
            payload,
        };
        assert_eq!(value.fields(), &[Value::Float(2.5)]);
        assert_eq!(value.variant_index(), VariantIndex::for_test(3));
    }

    #[test]
    fn test_expect_bool() {
        assert!(Value::Bool(true).expect_bool());
        assert!(!Value::Bool(false).expect_bool());
    }

    #[test]
    #[should_panic(expected = "expected a struct or enum value")]
    fn test_fields_of_other_value_panics() {
        let _ = Value::Unit.fields();
    }

    #[test]
    #[should_panic(expected = "expected an enum value")]
    fn test_variant_index_of_other_value_panics() {
        let _ = Value::Unit.variant_index();
    }

    #[test]
    #[should_panic(expected = "expected a Bool")]
    fn test_expect_bool_of_other_value_panics() {
        let _ = Value::Unit.expect_bool();
    }
}

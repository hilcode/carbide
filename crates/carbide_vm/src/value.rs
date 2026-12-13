use crate::ordered_value::OrderedValue;
use carbide_types::VariantIndex;
use imbl::{OrdMap, OrdSet, Vector};
use smol_str::SmolStr;
use std::sync::Arc;

/// A value on the operand stack. An `Option` is an enum value whose variant 0 is `None` and variant 1 is `Some`.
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
    /// A persistent sequence.
    List(Vector<Value>),
    /// A persistent map, ordered by key.
    Map(OrdMap<OrderedValue, Value>),
    /// A persistent set, ordered by element.
    Set(OrdSet<OrderedValue>),
}

impl Value {
    /// The value `None` of an `Option` type.
    #[must_use]
    pub fn none() -> Self {
        Self::Enum {
            variant_index: VariantIndex::NONE,
            payload: Arc::new([]),
        }
    }

    /// The value `(Some value)` of an `Option` type.
    #[must_use]
    pub fn some(value: Self) -> Self {
        Self::Enum {
            variant_index: VariantIndex::SOME,
            payload: Arc::new([value]),
        }
    }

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
    fn test_options() {
        assert_eq!(
            Value::none(),
            Value::Enum {
                variant_index: VariantIndex::NONE,
                payload: Arc::new([])
            }
        );
        assert_eq!(Value::some(Value::Int(3)).fields(), &[Value::Int(3)]);
        assert_eq!(Value::some(Value::Int(3)).variant_index(), VariantIndex::SOME);
        assert_eq!(Value::none().variant_index(), VariantIndex::NONE);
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

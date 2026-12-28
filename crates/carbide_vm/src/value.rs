use carbide_types::{LiteralValue, VariantIndex};
use smol_str::SmolStr;
use std::mem::take;
use std::ops::Deref;
use std::sync::Arc;

/// A value on the operand stack. It does not know its type: the instructions that use it do.
///
/// Integers of up to 64 bits share one variant for each signedness, and a `Float32` is stored widened to `f64`.
/// A new-type is stored as the value that it wraps.
///
/// Only tests compare whole values, because the derived comparison recurses once per level of nesting.
#[derive(Debug, Clone)]
#[cfg_attr(any(test, feature = "test-support"), derive(PartialEq))]
pub enum Value {
    Void,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Int128(i128),
    UInt128(u128),
    Float(f64),
    Char(char),
    String(SmolStr),
    /// The fields of a struct, in declaration order.
    Struct(SharedValueList),
    Enum {
        variant_index: VariantIndex,
        payload: SharedValueList,
    },
}

impl Value {
    /// # Panics
    ///
    /// If this is not a `Bool`.
    #[must_use]
    pub(crate) fn expect_bool(&self) -> bool {
        match self {
            Self::Bool(value) => *value,
            other => panic!("expected a Bool, found {other:?}"),
        }
    }

    /// The fields of a struct, or the payload of an enum value.
    ///
    /// # Panics
    ///
    /// If this is neither.
    #[must_use]
    pub(crate) fn parts(&self) -> &SharedValueList {
        match self {
            Self::Struct(parts) | Self::Enum { payload: parts, .. } => parts,
            other => panic!("expected a struct or enum value, found {other:?}"),
        }
    }

    /// # Panics
    ///
    /// If this is not an enum value.
    #[must_use]
    pub(crate) fn variant_index(&self) -> VariantIndex {
        match self {
            Self::Enum { variant_index, .. } => *variant_index,
            other => panic!("expected an enum value, found {other:?}"),
        }
    }
}

impl From<&LiteralValue> for Value {
    fn from(literal_value: &LiteralValue) -> Self {
        match literal_value {
            LiteralValue::Void => Self::Void,
            LiteralValue::Bool(value) => Self::Bool(*value),
            LiteralValue::I8(value) => Self::Int(i64::from(*value)),
            LiteralValue::I16(value) => Self::Int(i64::from(*value)),
            LiteralValue::I32(value) => Self::Int(i64::from(*value)),
            LiteralValue::I64(value) => Self::Int(*value),
            LiteralValue::I128(value) => Self::Int128(*value),
            LiteralValue::U8(value) => Self::UInt(u64::from(*value)),
            LiteralValue::U16(value) => Self::UInt(u64::from(*value)),
            LiteralValue::U32(value) => Self::UInt(u64::from(*value)),
            LiteralValue::U64(value) => Self::UInt(*value),
            LiteralValue::U128(value) => Self::UInt128(*value),
            LiteralValue::F32(value) => Self::Float(f64::from(*value)),
            LiteralValue::F64(value) => Self::Float(*value),
            LiteralValue::Char(value) => Self::Char(*value),
            LiteralValue::String(value) => Self::String(value.clone()),
        }
    }
}

/// How many levels of nesting are dropped by recursion, before what lies deeper is put aside for a loop.
const DROP_RECURSION_LIMIT: u8 = 32;

/// The values that a struct or enum value holds. They are shared, so copying a value never copies them.
///
/// A program can define any number of types that each hold the one before, so values can nest very deeply. Dropping
/// them therefore recurses only up to `DROP_RECURSION_LIMIT` levels, and continues with a loop below that. The loop
/// needs an allocation, which only values that nest deeper than the limit pay for.
#[derive(Debug, Clone, Default)]
#[cfg_attr(any(test, feature = "test-support"), derive(PartialEq))]
pub struct SharedValueList(
    /// `None` if there are no values, so that an empty list needs no allocation.
    Option<Arc<[Value]>>,
);

impl SharedValueList {
    /// Empties the lists that the values of this one hold, down to `levels` further down, and moves those below that
    /// to `deferred`. Shared lists are left alone.
    fn detach(&mut self, levels: u8, deferred: &mut Vec<SharedValueList>) {
        let Some(values): Option<&mut [Value]> = self.0.as_mut().and_then(Arc::get_mut) else {
            return;
        };
        for value in values {
            if let Value::Struct(parts) | Value::Enum { payload: parts, .. } = value {
                let taken: Self = take(parts);
                match levels.checked_sub(1) {
                    Some(levels_below) => taken.release(levels_below, deferred),
                    // An empty list holds nothing to defer, and deferring it would still allocate.
                    None if taken.0.is_some() => deferred.push(taken),
                    None => {}
                }
            }
        }
    }

    /// Detaches what is nested in this list, down to `levels` further down, and then lets go of its values.
    fn release(mut self, levels: u8, deferred: &mut Vec<SharedValueList>) {
        self.detach(levels, deferred);
        // Dropping the `Arc` here leaves nothing for `Drop` to walk over a second time.
        drop(self.0.take());
    }
}

impl Drop for SharedValueList {
    fn drop(&mut self) {
        let mut deferred: Vec<Self> = Vec::new();
        self.detach(DROP_RECURSION_LIMIT, &mut deferred);
        while let Some(parts) = deferred.pop() {
            parts.release(DROP_RECURSION_LIMIT, &mut deferred);
        }
    }
}

impl Deref for SharedValueList {
    type Target = [Value];

    fn deref(&self) -> &[Value] {
        self.0.as_deref().unwrap_or_default()
    }
}

impl FromIterator<Value> for SharedValueList {
    fn from_iter<Values: IntoIterator<Item = Value>>(values: Values) -> Self {
        let values: Values::IntoIter = values.into_iter();
        if values.size_hint().1 == Some(0) {
            return Self::default();
        }
        // Collecting straight into the `Arc` allocates only once if the length is known.
        let collected: Arc<[Value]> = values.collect();
        Self((!collected.is_empty()).then_some(collected))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Value {
        pub(crate) fn structure(values: Vec<Value>) -> Value {
            Value::Struct(values.into_iter().collect())
        }
    }

    #[test]
    fn test_parts_of_zero_one_and_many_values() {
        assert!(Value::structure(Vec::new()).parts().is_empty());
        assert_eq!(**Value::structure(vec![Value::Int(1)]).parts(), [Value::Int(1)]);
        let many: Value = Value::structure(vec![Value::Int(1), Value::Bool(true)]);
        assert_eq!(**many.parts(), [Value::Int(1), Value::Bool(true)]);
    }

    #[test]
    fn test_an_empty_list_needs_no_allocation() {
        let without_values: SharedValueList = Vec::new().into_iter().collect();
        assert!(without_values.0.is_none());
        // The length of this iterator is not known before it has been used up.
        let filtered: SharedValueList = vec![Value::Void].into_iter().filter(|_: &Value| false).collect();
        assert!(filtered.0.is_none());
    }

    impl SharedValueList {
        /// A list whose first value holds a list, and so on, `levels` deep.
        fn nested(levels: u8) -> SharedValueList {
            SharedValueList::nested_around([Value::Int(1)].into_iter().collect(), levels)
        }

        /// `nested`, with `innermost` as the list at the bottom.
        fn nested_around(innermost: SharedValueList, levels: u8) -> SharedValueList {
            let mut parts: SharedValueList = innermost;
            for _ in 0..levels {
                parts = [Value::Struct(parts), Value::Int(2)].into_iter().collect();
            }
            parts
        }
    }

    #[test]
    fn test_only_values_nested_beyond_the_limit_are_deferred() {
        for (levels, deferred_count) in [(0, 0), (1, 0), (DROP_RECURSION_LIMIT, 0), (DROP_RECURSION_LIMIT + 1, 1)] {
            let mut deferred: Vec<SharedValueList> = Vec::new();
            SharedValueList::nested(levels).detach(DROP_RECURSION_LIMIT, &mut deferred);
            assert_eq!(deferred.len(), deferred_count, "{levels}");
        }
    }

    #[test]
    fn test_an_empty_list_beyond_the_limit_is_not_deferred() {
        let mut deferred: Vec<SharedValueList> = Vec::new();
        SharedValueList::nested_around(SharedValueList::default(), DROP_RECURSION_LIMIT + 1)
            .detach(DROP_RECURSION_LIMIT, &mut deferred);
        assert!(deferred.is_empty());
    }

    #[test]
    fn test_several_deeply_nested_values_are_dropped() {
        let mut value: Value = Value::Void;
        for _ in 0..100_000 {
            value = Value::structure(vec![
                value,
                Value::Struct(SharedValueList::nested(2)),
                Value::structure(Vec::new()),
            ]);
        }
        drop(value);
    }

    #[test]
    fn test_deeply_nested_values_are_dropped_without_recursion() {
        let mut value: Value = Value::Void;
        for _ in 0..1_000_000 {
            value = Value::structure(vec![value]);
        }
        drop(value);
    }

    #[test]
    fn test_deeply_nested_values_that_share_their_parts_are_dropped_without_recursion() {
        let mut value: Value = Value::Void;
        for _ in 0..1_000_000 {
            value = Value::structure(vec![value.clone(), value]);
        }
        drop(value);
    }

    #[test]
    fn test_dropping_one_copy_leaves_shared_parts_alone() {
        let inner: Value = Value::structure(vec![Value::Int(1)]);
        let outer: Value = Value::structure(vec![inner.clone()]);
        drop(outer.clone());
        assert_eq!(**outer.parts(), [inner]);
    }

    #[test]
    #[should_panic(expected = "expected a Bool")]
    fn test_expect_bool_of_another_value_panics() {
        let _ = Value::Void.expect_bool();
    }

    #[test]
    #[should_panic(expected = "expected a struct or enum value")]
    fn test_parts_of_another_value_panics() {
        let _ = Value::Void.parts();
    }

    #[test]
    #[should_panic(expected = "expected an enum value")]
    fn test_variant_of_another_value_panics() {
        let _ = Value::Void.variant_index();
    }
}

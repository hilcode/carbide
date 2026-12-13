use crate::value::Value;
use std::cmp::Ordering;

/// A value with the total order that maps and sets keep their keys in.
///
/// Keys of one map or set always have the same type, so the order only has to compare values of the same variant:
/// numbers by value (floats by IEEE 754 `totalOrder`, except that `-0.0` and `0.0` are equal, so `NaN` comes after
/// every other float and is equal to itself), characters by code point, strings bytewise, `false` before `true`, and
/// structs, enum values, and collections element by element. An enum value orders by its variant first.
#[derive(Debug, Clone)]
pub struct OrderedValue(Value);

impl OrderedValue {
    #[must_use]
    pub const fn new(value: Value) -> Self {
        Self(value)
    }

    #[must_use]
    pub const fn value(&self) -> &Value {
        &self.0
    }

    #[must_use]
    pub fn into_value(self) -> Value {
        self.0
    }

    /// # Panics
    /// Panics if the values are not of the same type, which the checker rules out.
    fn compare(left: &Value, right: &Value) -> Ordering {
        match (left, right) {
            (Value::Unit, Value::Unit) => Ordering::Equal,
            (Value::Bool(left), Value::Bool(right)) => left.cmp(right),
            (Value::Int(left), Value::Int(right)) => left.cmp(right),
            (Value::UInt(left), Value::UInt(right)) => left.cmp(right),
            (Value::Int128(left), Value::Int128(right)) => left.cmp(right),
            (Value::UInt128(left), Value::UInt128(right)) => left.cmp(right),
            // `-0.0` and `0.0` are equal, as they are to `==`; only `NaN` needs `total_cmp` to be ordered at all.
            (Value::Float(left), Value::Float(right)) if left == right => Ordering::Equal,
            (Value::Float(left), Value::Float(right)) => left.total_cmp(right),
            (Value::Char(left), Value::Char(right)) => left.cmp(right),
            (Value::String(left), Value::String(right)) => left.as_str().cmp(right.as_str()),
            (Value::Struct(left), Value::Struct(right)) => Self::compare_sequences(left.iter(), right.iter()),
            (
                Value::Enum {
                    variant_index: left_variant,
                    payload: left_payload,
                },
                Value::Enum {
                    variant_index: right_variant,
                    payload: right_payload,
                },
            ) => left_variant
                .cmp(right_variant)
                .then_with(|| Self::compare_sequences(left_payload.iter(), right_payload.iter())),
            (Value::List(left), Value::List(right)) => Self::compare_sequences(left.iter(), right.iter()),
            (Value::Set(left), Value::Set(right)) => Self::compare_sequences(
                left.iter().map(OrderedValue::value),
                right.iter().map(OrderedValue::value),
            ),
            (Value::Map(left), Value::Map(right)) => Self::compare_sequences(
                left.iter()
                    .flat_map(|(key, value): (&OrderedValue, &Value)| [key.value(), value]),
                right
                    .iter()
                    .flat_map(|(key, value): (&OrderedValue, &Value)| [key.value(), value]),
            ),
            (left, right) => panic!("values of different types cannot be compared: {left:?} and {right:?}"),
        }
    }

    /// Compares element by element. A sequence that is a prefix of another comes first.
    fn compare_sequences<'values>(
        mut left: impl Iterator<Item = &'values Value>,
        mut right: impl Iterator<Item = &'values Value>,
    ) -> Ordering {
        loop {
            match (left.next(), right.next()) {
                (None, None) => return Ordering::Equal,
                (None, Some(_)) => return Ordering::Less,
                (Some(_), None) => return Ordering::Greater,
                (Some(left_element), Some(right_element)) => {
                    let ordering: Ordering = Self::compare(left_element, right_element);
                    if ordering != Ordering::Equal {
                        return ordering;
                    }
                }
            }
        }
    }
}

impl PartialEq for OrderedValue {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for OrderedValue {}

impl PartialOrd for OrderedValue {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for OrderedValue {
    fn cmp(&self, other: &Self) -> Ordering {
        Self::compare(&self.0, &other.0)
    }
}

#[cfg(test)]
mod tests {
    use super::OrderedValue;
    use crate::value::Value;
    use carbide_types::VariantIndex;
    use smol_str::SmolStr;
    use std::cmp::Ordering;

    fn order(left: Value, right: Value) -> Ordering {
        OrderedValue::new(left).cmp(&OrderedValue::new(right))
    }

    fn string(text: &str) -> Value {
        Value::String(SmolStr::new(text))
    }

    fn list(elements: Vec<Value>) -> Value {
        Value::List(elements.into_iter().collect())
    }

    fn variant(variant_index: u16, payload: Vec<Value>) -> Value {
        Value::Enum {
            variant_index: VariantIndex::for_test(variant_index),
            payload: payload.into(),
        }
    }

    #[test]
    fn test_primitives_order_by_value() {
        assert_eq!(order(Value::Unit, Value::Unit), Ordering::Equal);
        assert_eq!(order(Value::Bool(false), Value::Bool(true)), Ordering::Less);
        assert_eq!(order(Value::Int(-1), Value::Int(1)), Ordering::Less);
        assert_eq!(order(Value::UInt(2), Value::UInt(1)), Ordering::Greater);
        assert_eq!(order(Value::Int128(-5), Value::Int128(-5)), Ordering::Equal);
        assert_eq!(order(Value::UInt128(1), Value::UInt128(2)), Ordering::Less);
        assert_eq!(order(Value::Char('a'), Value::Char('b')), Ordering::Less);
        assert_eq!(order(string("ab"), string("b")), Ordering::Less);
        assert_eq!(order(string(""), string("a")), Ordering::Less);
    }

    #[test]
    fn test_floats_have_a_total_order() {
        assert_eq!(order(Value::Float(-0.0), Value::Float(0.0)), Ordering::Equal);
        assert_eq!(order(Value::Float(0.0), Value::Float(-0.0)), Ordering::Equal);
        assert_eq!(order(Value::Float(-0.0), Value::Float(1.0)), Ordering::Less);
        assert_eq!(order(Value::Float(-1.0), Value::Float(-0.0)), Ordering::Less);
        assert_eq!(
            order(Value::Float(f64::INFINITY), Value::Float(f64::NAN)),
            Ordering::Less
        );
        assert_eq!(order(Value::Float(f64::NAN), Value::Float(f64::NAN)), Ordering::Equal);
        assert_eq!(
            order(Value::Float(f64::NEG_INFINITY), Value::Float(-1.0)),
            Ordering::Less
        );
        assert_eq!(
            OrderedValue::new(Value::Float(f64::NAN)),
            OrderedValue::new(Value::Float(f64::NAN))
        );
    }

    #[test]
    fn test_structs_and_enums_order_by_parts() {
        let point = |first: i64, second: i64| Value::Struct(vec![Value::Int(first), Value::Int(second)].into());
        assert_eq!(order(point(1, 9), point(2, 0)), Ordering::Less);
        assert_eq!(order(point(1, 2), point(1, 3)), Ordering::Less);
        assert_eq!(order(point(1, 2), point(1, 2)), Ordering::Equal);
        assert_eq!(
            order(Value::Struct(vec![].into()), Value::Struct(vec![].into())),
            Ordering::Equal
        );
        assert_eq!(
            order(variant(0, vec![Value::Int(9)]), variant(1, vec![])),
            Ordering::Less
        );
        assert_eq!(
            order(variant(1, vec![Value::Int(1)]), variant(1, vec![Value::Int(2)])),
            Ordering::Less
        );
    }

    #[test]
    fn test_collections_order_element_by_element() {
        assert_eq!(order(list(vec![]), list(vec![])), Ordering::Equal);
        assert_eq!(order(list(vec![]), list(vec![Value::Int(0)])), Ordering::Less);
        assert_eq!(order(list(vec![Value::Int(1)]), list(vec![])), Ordering::Greater);
        assert_eq!(
            order(list(vec![Value::Int(1), Value::Int(2)]), list(vec![Value::Int(1)])),
            Ordering::Greater
        );
        assert_eq!(
            order(
                list(vec![Value::Int(1), Value::Int(2)]),
                list(vec![Value::Int(1), Value::Int(3)])
            ),
            Ordering::Less
        );
        let set = |elements: Vec<i64>| {
            Value::Set(
                elements
                    .into_iter()
                    .map(|element: i64| OrderedValue::new(Value::Int(element)))
                    .collect(),
            )
        };
        assert_eq!(order(set(vec![1, 2]), set(vec![2])), Ordering::Less);
        assert_eq!(order(set(vec![]), set(vec![])), Ordering::Equal);
        let map = |entries: Vec<(i64, i64)>| {
            Value::Map(
                entries
                    .into_iter()
                    .map(|(key, value): (i64, i64)| (OrderedValue::new(Value::Int(key)), Value::Int(value)))
                    .collect(),
            )
        };
        assert_eq!(order(map(vec![(1, 1)]), map(vec![(1, 2)])), Ordering::Less);
        assert_eq!(order(map(vec![(1, 1), (2, 2)]), map(vec![(1, 1)])), Ordering::Greater);
        assert_eq!(order(map(vec![]), map(vec![])), Ordering::Equal);
    }

    #[test]
    fn test_accessors() {
        let ordered: OrderedValue = OrderedValue::new(Value::Int(4));
        assert_eq!(ordered.value(), &Value::Int(4));
        assert_eq!(
            ordered.partial_cmp(&OrderedValue::new(Value::Int(5))),
            Some(Ordering::Less)
        );
        assert_eq!(ordered.into_value(), Value::Int(4));
    }

    #[test]
    #[should_panic(expected = "different types")]
    fn test_values_of_different_types_cannot_be_compared() {
        let _ = order(Value::Int(1), Value::Bool(true));
    }
}

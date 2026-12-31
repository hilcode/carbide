//! The order in which maps and sets keep their keys and elements.

use crate::value::{ContentsIdentity, Elements, Value};
use smallvec::SmallVec;
use std::cmp::Ordering;
use std::collections::HashSet;

/// The values that are still to be compared of two compound values.
type OpenPair<'values> = (Elements<'values>, Elements<'values>);

/// A value with the total order that maps and sets use.
///
/// The keys of one map or set have one type, so only values of one type are ever compared. Numbers are ordered by
/// value, characters by code point, strings bytewise, and `false` comes before `true`. Floats are ordered by IEEE 754
/// `totalOrder`, except that every `NaN` is the same key, which comes after every other float. Structs and collections are ordered element by element, a shorter one before a longer one that starts with
/// it, and enum values by variant first.
#[derive(Debug, Clone)]
pub struct OrderedValue(Value);

impl OrderedValue {
    #[must_use]
    pub const fn new(value: Value) -> Self {
        Self(value)
    }

    pub(crate) const fn value(&self) -> &Value {
        &self.0
    }

    pub(crate) fn into_value(self) -> Value {
        self.0
    }
}

/// One comparison of two values. Values nest without limit, so it keeps what is left to compare on a stack of its own.
#[derive(Default)]
struct KeyComparison<'values> {
    /// Values seldom nest deeply, so comparing them usually allocates nothing.
    open: SmallVec<[OpenPair<'values>; 2]>,
    /// The nested pairs that have been looked into. A value can hold one and the same part any number of times, so
    /// without this the time to compare two values can double with every level of them.
    met: HashSet<(ContentsIdentity, ContentsIdentity)>,
}

impl<'values> KeyComparison<'values> {
    fn compare(mut self, left: &'values Value, right: &'values Value) -> Ordering {
        let mut ordering: Ordering = self.compare_outermost(left, right);
        while ordering == Ordering::Equal {
            let Some((left_elements, right_elements)): Option<&mut OpenPair<'values>> = self.open.last_mut() else {
                break;
            };
            match (left_elements.next(), right_elements.next()) {
                (Some(left), Some(right)) => ordering = self.compare_outermost(left, right),
                (None, None) => {
                    self.open.pop();
                }
                (None, Some(_)) => ordering = Ordering::Less,
                (Some(_), None) => ordering = Ordering::Greater,
            }
        }
        ordering
    }

    /// Compares what can be compared of two values without looking inside them, and leaves the rest on `open`.
    ///
    /// # Panics
    ///
    /// If the values are not of one type, which the checker rules out.
    fn compare_outermost(&mut self, left: &'values Value, right: &'values Value) -> Ordering {
        match (left, right) {
            (Value::Void, Value::Void) => Ordering::Equal,
            (Value::Bool(left), Value::Bool(right)) => left.cmp(right),
            (Value::Int(left), Value::Int(right)) => left.cmp(right),
            (Value::UInt(left), Value::UInt(right)) => left.cmp(right),
            (Value::Int128(left), Value::Int128(right)) => left.cmp(right),
            (Value::UInt128(left), Value::UInt128(right)) => left.cmp(right),
            (Value::Float(left), Value::Float(right)) => left.key_order(*right),
            (Value::Char(left), Value::Char(right)) => left.cmp(right),
            (Value::String(left), Value::String(right)) => left.cmp(right),
            _ if left.is_compound() && right.is_compound() => {
                let variants: Ordering = match (left, right) {
                    (Value::Enum { .. }, Value::Enum { .. }) => left.variant_index().cmp(&right.variant_index()),
                    _ => Ordering::Equal,
                };
                if variants == Ordering::Equal && self.needs_a_look_inside(left, right) {
                    self.open.push((left.elements(), right.elements()));
                }
                variants
            }
            _ => panic!("values of different types cannot be compared: {left:?} and {right:?}"),
        }
    }

    /// Whether the parts of two compound values have to be compared. They do not if both values hold the very same
    /// parts, or if this pair has been met before: then its parts were found to be equal, or the comparison would have
    /// ended there.
    fn needs_a_look_inside(&mut self, left: &Value, right: &Value) -> bool {
        let (Some(left), Some(right)): (Option<ContentsIdentity>, Option<ContentsIdentity>) =
            (left.contents_identity(), right.contents_identity())
        else {
            return true;
        };
        // The outermost pair cannot be met again, so comparing flat values allocates nothing for `met`.
        left != right && (self.open.is_empty() || self.met.insert((left, right)))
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
        KeyComparison::default().compare(&self.0, &other.0)
    }
}

#[cfg(test)]
mod tests {
    use super::OrderedValue;
    use crate::value::{SharedList, SharedMap, SharedSet, Value};
    use carbide_types::VariantIndex;
    use std::cmp::Ordering;

    fn compare(left: Value, right: Value) -> Ordering {
        let (left, right): (OrderedValue, OrderedValue) = (OrderedValue::new(left), OrderedValue::new(right));
        assert_eq!(right.cmp(&left), left.cmp(&right).reverse());
        assert_eq!(left.partial_cmp(&right), Some(left.cmp(&right)));
        assert_eq!(left == right, left.cmp(&right) == Ordering::Equal);
        left.cmp(&right)
    }

    fn list(numbers: &[i64]) -> Value {
        Value::List(numbers.iter().copied().map(Value::Int).collect())
    }

    fn structure(values: Vec<Value>) -> Value {
        Value::Struct(values.into_iter().collect())
    }

    #[test]
    fn test_primitive_values_are_ordered_by_value() {
        for (smaller, greater) in [
            (Value::Bool(false), Value::Bool(true)),
            (Value::Int(-1), Value::Int(1)),
            (Value::UInt(1), Value::UInt(2)),
            (Value::Int128(-1), Value::Int128(1)),
            (Value::UInt128(1), Value::UInt128(2)),
            (Value::Char('a'), Value::Char('b')),
            (Value::String("a".into()), Value::String("ab".into())),
        ] {
            assert_eq!(compare(smaller.clone(), greater), Ordering::Less);
            assert_eq!(compare(smaller.clone(), smaller), Ordering::Equal);
        }
        assert_eq!(compare(Value::Void, Value::Void), Ordering::Equal);
    }

    #[test]
    fn test_floats_are_totally_ordered_with_one_zero_and_one_nan() {
        let ascending: [f64; 5] = [f64::NEG_INFINITY, -1.0, 0.0, f64::INFINITY, f64::NAN];
        for pair in ascending.windows(2) {
            assert_eq!(compare(Value::float(pair[0]), Value::float(pair[1])), Ordering::Less);
        }
        assert_eq!(compare(Value::float(-0.0), Value::float(0.0)), Ordering::Equal);
        assert_eq!(
            compare(Value::float(-f64::NAN), Value::float(f64::NAN)),
            Ordering::Equal
        );
    }

    #[test]
    fn test_compound_values_are_ordered_element_by_element() {
        assert_eq!(compare(list(&[]), list(&[])), Ordering::Equal);
        assert_eq!(compare(list(&[]), list(&[1])), Ordering::Less);
        assert_eq!(compare(list(&[1, 2]), list(&[1])), Ordering::Greater);
        assert_eq!(compare(list(&[1, 9]), list(&[2])), Ordering::Less);
        assert_eq!(compare(list(&[1, 2]), list(&[1, 2])), Ordering::Equal);
        assert_eq!(
            compare(
                structure(vec![list(&[1]), Value::Int(2)]),
                structure(vec![list(&[1]), Value::Int(1)])
            ),
            Ordering::Greater
        );
        let set = |numbers: &[i64]| Value::Set(numbers.iter().copied().map(Value::Int).collect::<SharedSet>());
        assert_eq!(compare(set(&[2, 1]), set(&[1, 3])), Ordering::Less);
        let map = |key: i64, value: i64| {
            Value::Map(
                [(Value::Int(key), Value::Int(value))]
                    .into_iter()
                    .collect::<SharedMap>(),
            )
        };
        assert_eq!(compare(map(1, 2), map(1, 3)), Ordering::Less);
        assert_eq!(compare(map(2, 0), map(1, 9)), Ordering::Greater);
    }

    #[test]
    fn test_enum_values_are_ordered_by_variant_and_then_payload() {
        let variant = |position: u16, number: i64| Value::Enum {
            variant_index: VariantIndex::at(position),
            payload: [Value::Int(number)].into_iter().collect(),
        };
        assert_eq!(compare(variant(0, 9), variant(1, 1)), Ordering::Less);
        assert_eq!(compare(variant(1, 2), variant(1, 1)), Ordering::Greater);
        assert_eq!(compare(Value::none(), Value::some(Value::Int(0))), Ordering::Less);
    }

    #[test]
    fn test_deeply_nested_values_are_compared_without_recursion() {
        let nested = |innermost: i64| {
            (0..100_000).fold(Value::Int(innermost), |value: Value, _| {
                Value::List([value].into_iter().collect::<SharedList>())
            })
        };
        assert_eq!(compare(nested(1), nested(2)), Ordering::Less);
    }

    #[test]
    fn test_values_that_share_their_parts_are_not_walked() {
        // Walked, this would take `2^100` comparisons.
        let value: Value = (0..100).fold(Value::Int(0), |value: Value, _| structure(vec![value.clone(), value]));
        assert_eq!(compare(value.clone(), value), Ordering::Equal);
    }

    #[test]
    fn test_parts_that_are_met_again_are_not_walked_again() {
        // Built twice, so that the two share nothing with each other. Walked, this would take `2^100` comparisons.
        let doubled = |innermost: i64| {
            (0..100).fold(list(&[innermost]), |value: Value, _| {
                structure(vec![value.clone(), value])
            })
        };
        assert_eq!(compare(doubled(0), doubled(0)), Ordering::Equal);
        assert_eq!(compare(doubled(0), doubled(1)), Ordering::Less);
    }

    #[test]
    fn test_a_difference_after_parts_that_are_met_again_is_found() {
        let pair_and_number = |number: i64| {
            let part: Value = list(&[1]);
            structure(vec![structure(vec![part.clone(), part]), Value::Int(number)])
        };
        assert_eq!(compare(pair_and_number(1), pair_and_number(2)), Ordering::Less);
    }

    #[test]
    #[should_panic(expected = "values of different types cannot be compared")]
    fn test_comparing_values_of_different_types_panics() {
        let _ = OrderedValue::new(Value::Int(1)).cmp(&OrderedValue::new(list(&[])));
    }
}

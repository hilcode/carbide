use crate::ordered_value::OrderedValue;
use crate::value::Value;
use carbide_ast::CollectionOperation;
use imbl::Vector;
use smallvec::{IntoIter, SmallVec};

/// The operations on collections, applied to values whose types the checker has verified.
///
/// Collections are persistent: every operation returns a new collection and leaves the old one unchanged. The
/// arguments are taken by value, so a collection that nothing else refers to is updated in place.
pub(crate) struct Collections;

impl Collections {
    /// Applies `operation` to `arguments`.
    ///
    /// # Panics
    /// Panics if the arguments do not fit the operation, which the checker rules out.
    pub(crate) fn apply(operation: CollectionOperation, arguments: SmallVec<[Value; 3]>) -> Value {
        let mut arguments: IntoIter<[Value; 3]> = arguments.into_iter();
        let mut next = || -> Value {
            arguments
                .next()
                .expect("the checker gives an operation all of its arguments")
        };
        match operation {
            CollectionOperation::List => Value::List(arguments.collect()),
            CollectionOperation::Size => Self::count(match next() {
                Value::List(list) => list.len(),
                Value::Map(map) => map.len(),
                Value::Set(set) => set.len(),
                other => panic!("`size` does not apply to {other:?}"),
            }),
            CollectionOperation::Get => match (next(), next()) {
                (Value::List(list), Value::UInt(index)) => Self::option(
                    usize::try_from(index)
                        .ok()
                        .and_then(|position: usize| list.get(position)),
                ),
                (Value::Map(map), key) => Self::option(map.get(&OrderedValue::new(key))),
                (collection, key) => panic!("`get` does not apply to {collection:?} and {key:?}"),
            },
            CollectionOperation::First => Self::option(Self::list(next()).front()),
            CollectionOperation::Last => Self::option(Self::list(next()).back()),
            CollectionOperation::Append => {
                let (mut list, element): (Vector<Value>, Value) = (Self::list(next()), next());
                list.push_back(element);
                Value::List(list)
            }
            CollectionOperation::Prepend => {
                let (mut list, element): (Vector<Value>, Value) = (Self::list(next()), next());
                list.push_front(element);
                Value::List(list)
            }
            CollectionOperation::Concat => {
                let (mut first, second): (Vector<Value>, Vector<Value>) = (Self::list(next()), Self::list(next()));
                first.append(second);
                Value::List(first)
            }
            CollectionOperation::Insert => match (next(), next()) {
                (Value::Map(mut map), key) => {
                    map.insert(OrderedValue::new(key), next());
                    Value::Map(map)
                }
                (Value::Set(mut set), element) => {
                    set.insert(OrderedValue::new(element));
                    Value::Set(set)
                }
                (collection, key) => panic!("`insert` does not apply to {collection:?} and {key:?}"),
            },
            CollectionOperation::Remove => match (next(), next()) {
                (Value::Map(mut map), key) => {
                    map.remove(&OrderedValue::new(key));
                    Value::Map(map)
                }
                (Value::Set(mut set), element) => {
                    set.remove(&OrderedValue::new(element));
                    Value::Set(set)
                }
                (collection, key) => panic!("`remove` does not apply to {collection:?} and {key:?}"),
            },
            CollectionOperation::Contains => match (next(), next()) {
                (Value::Map(map), key) => Value::Bool(map.contains_key(&OrderedValue::new(key))),
                (Value::Set(set), element) => Value::Bool(set.contains(&OrderedValue::new(element))),
                (collection, key) => panic!("`contains` does not apply to {collection:?} and {key:?}"),
            },
        }
    }

    fn list(value: Value) -> Vector<Value> {
        let Value::List(list) = value else {
            panic!("expected a list, found {value:?}");
        };
        list
    }

    fn count(length: usize) -> Value {
        Value::UInt(u64::try_from(length).expect("a collection has at most `u64::MAX` elements"))
    }

    fn option(found: Option<&Value>) -> Value {
        found.map_or_else(Value::none, |value: &Value| Value::some(value.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::Collections;
    use crate::ordered_value::OrderedValue;
    use crate::value::Value;
    use carbide_ast::CollectionOperation;
    use imbl::OrdSet;
    use std::any::Any;
    use std::panic::catch_unwind;

    fn int(number: i64) -> Value {
        Value::Int(number)
    }

    fn list(numbers: &[i64]) -> Value {
        Value::List(numbers.iter().copied().map(int).collect())
    }

    fn set(numbers: &[i64]) -> Value {
        Value::Set(
            numbers
                .iter()
                .map(|&number: &i64| OrderedValue::new(int(number)))
                .collect(),
        )
    }

    fn map(entries: &[(i64, i64)]) -> Value {
        Value::Map(
            entries
                .iter()
                .map(|&(key, value): &(i64, i64)| (OrderedValue::new(int(key)), int(value)))
                .collect(),
        )
    }

    fn apply(operation: CollectionOperation, arguments: &[Value]) -> Value {
        Collections::apply(operation, arguments.iter().cloned().collect())
    }

    #[test]
    fn test_size_of_empty_single_and_many_elements() {
        for (collection, size) in [
            (list(&[]), 0),
            (list(&[5]), 1),
            (list(&[5, 6, 7]), 3),
            (set(&[]), 0),
            (set(&[1, 1, 2]), 2),
            (map(&[]), 0),
            (map(&[(1, 1), (2, 2), (1, 3)]), 2),
        ] {
            assert_eq!(apply(CollectionOperation::Size, &[collection]), Value::UInt(size));
        }
    }

    #[test]
    fn test_get_from_a_list_and_a_map() {
        let numbers: Value = list(&[10, 20, 30]);
        assert_eq!(
            apply(CollectionOperation::Get, &[numbers.clone(), Value::UInt(0)]),
            Value::some(int(10))
        );
        assert_eq!(
            apply(CollectionOperation::Get, &[numbers.clone(), Value::UInt(2)]),
            Value::some(int(30))
        );
        assert_eq!(
            apply(CollectionOperation::Get, &[numbers.clone(), Value::UInt(3)]),
            Value::none()
        );
        assert_eq!(
            apply(CollectionOperation::Get, &[numbers, Value::UInt(u64::MAX)]),
            Value::none()
        );
        assert_eq!(
            apply(CollectionOperation::Get, &[list(&[]), Value::UInt(0)]),
            Value::none()
        );
        let entries: Value = map(&[(1, 100), (2, 200)]);
        assert_eq!(
            apply(CollectionOperation::Get, &[entries.clone(), int(2)]),
            Value::some(int(200))
        );
        assert_eq!(apply(CollectionOperation::Get, &[entries, int(3)]), Value::none());
        assert_eq!(apply(CollectionOperation::Get, &[map(&[]), int(3)]), Value::none());
    }

    #[test]
    fn test_first_and_last_of_empty_single_and_many_elements() {
        assert_eq!(apply(CollectionOperation::First, &[list(&[])]), Value::none());
        assert_eq!(apply(CollectionOperation::Last, &[list(&[])]), Value::none());
        assert_eq!(apply(CollectionOperation::First, &[list(&[4])]), Value::some(int(4)));
        assert_eq!(apply(CollectionOperation::Last, &[list(&[4])]), Value::some(int(4)));
        assert_eq!(
            apply(CollectionOperation::First, &[list(&[1, 2, 3])]),
            Value::some(int(1))
        );
        assert_eq!(
            apply(CollectionOperation::Last, &[list(&[1, 2, 3])]),
            Value::some(int(3))
        );
    }

    #[test]
    fn test_append_prepend_and_concat_leave_their_arguments_unchanged() {
        let original: Value = list(&[1, 2]);
        assert_eq!(
            apply(CollectionOperation::Append, &[original.clone(), int(3)]),
            list(&[1, 2, 3])
        );
        assert_eq!(
            apply(CollectionOperation::Prepend, &[original.clone(), int(0)]),
            list(&[0, 1, 2])
        );
        assert_eq!(apply(CollectionOperation::Append, &[list(&[]), int(3)]), list(&[3]));
        assert_eq!(
            apply(CollectionOperation::Concat, &[original.clone(), list(&[3, 4])]),
            list(&[1, 2, 3, 4])
        );
        assert_eq!(apply(CollectionOperation::Concat, &[list(&[]), list(&[])]), list(&[]));
        assert_eq!(
            apply(CollectionOperation::Concat, &[original.clone(), list(&[])]),
            original
        );
        assert_eq!(original, list(&[1, 2]));
    }

    #[test]
    fn test_insert_replaces_and_remove_ignores_missing_entries() {
        let entries: Value = map(&[(1, 100)]);
        assert_eq!(
            apply(CollectionOperation::Insert, &[entries.clone(), int(2), int(200)]),
            map(&[(1, 100), (2, 200)])
        );
        assert_eq!(
            apply(CollectionOperation::Insert, &[entries.clone(), int(1), int(7)]),
            map(&[(1, 7)])
        );
        assert_eq!(apply(CollectionOperation::Remove, &[entries.clone(), int(1)]), map(&[]));
        assert_eq!(apply(CollectionOperation::Remove, &[entries.clone(), int(9)]), entries);
        assert_eq!(entries, map(&[(1, 100)]));
        let elements: Value = set(&[1]);
        assert_eq!(
            apply(CollectionOperation::Insert, &[elements.clone(), int(2)]),
            set(&[1, 2])
        );
        assert_eq!(
            apply(CollectionOperation::Insert, &[elements.clone(), int(1)]),
            elements
        );
        assert_eq!(
            apply(CollectionOperation::Remove, &[elements.clone(), int(1)]),
            set(&[])
        );
        assert_eq!(
            apply(CollectionOperation::Remove, &[elements.clone(), int(9)]),
            elements
        );
    }

    #[test]
    fn test_contains() {
        assert_eq!(
            apply(CollectionOperation::Contains, &[map(&[(1, 1)]), int(1)]),
            Value::Bool(true)
        );
        assert_eq!(
            apply(CollectionOperation::Contains, &[map(&[(1, 1)]), int(2)]),
            Value::Bool(false)
        );
        assert_eq!(
            apply(CollectionOperation::Contains, &[map(&[]), int(2)]),
            Value::Bool(false)
        );
        assert_eq!(
            apply(CollectionOperation::Contains, &[set(&[1, 2]), int(2)]),
            Value::Bool(true)
        );
        assert_eq!(
            apply(CollectionOperation::Contains, &[set(&[]), int(2)]),
            Value::Bool(false)
        );
    }

    #[test]
    fn test_float_keys_treat_the_zeros_alike_and_nan_as_a_key() {
        let entries: Value = Value::Map(
            [(OrderedValue::new(Value::Float(f64::NAN)), int(1))]
                .into_iter()
                .collect(),
        );
        assert_eq!(
            apply(CollectionOperation::Get, &[entries.clone(), Value::Float(f64::NAN)]),
            Value::some(int(1))
        );
        assert_eq!(
            apply(CollectionOperation::Get, &[entries, Value::Float(0.0)]),
            Value::none()
        );
        let zeros: Value = apply(
            CollectionOperation::Insert,
            &[
                apply(
                    CollectionOperation::Insert,
                    &[Value::Set(OrdSet::new()), Value::Float(0.0)],
                ),
                Value::Float(-0.0),
            ],
        );
        assert_eq!(apply(CollectionOperation::Size, &[zeros]), Value::UInt(1));
    }

    #[test]
    fn test_list_literals_collect_their_arguments() {
        assert_eq!(apply(CollectionOperation::List, &[int(1)]), list(&[1]));
        assert_eq!(
            apply(CollectionOperation::List, &[int(1), int(2), int(3), int(4)]),
            list(&[1, 2, 3, 4])
        );
    }

    #[test]
    fn test_operations_that_do_not_fit_panic() {
        for (operation, arguments, message) in [
            (CollectionOperation::Size, vec![Value::Unit], "`size` does not apply"),
            (
                CollectionOperation::Get,
                vec![Value::Unit, int(0)],
                "`get` does not apply",
            ),
            (CollectionOperation::First, vec![Value::Unit], "expected a list"),
            (
                CollectionOperation::Insert,
                vec![Value::Unit, int(0)],
                "`insert` does not apply",
            ),
            (
                CollectionOperation::Remove,
                vec![Value::Unit, int(0)],
                "`remove` does not apply",
            ),
            (
                CollectionOperation::Contains,
                vec![Value::Unit, int(0)],
                "`contains` does not apply",
            ),
        ] {
            let outcome: Result<Value, Box<dyn Any + Send>> = catch_unwind(|| apply(operation, &arguments));
            let payload: Box<dyn Any + Send> = outcome.expect_err("the operation panics");
            let text: &str = payload.downcast_ref::<String>().map_or("", String::as_str);
            assert!(text.contains(message), "{operation}: {text}");
        }
    }
}

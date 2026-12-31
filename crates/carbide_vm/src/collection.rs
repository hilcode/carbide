//! The built-in functions on collections, applied to values whose types the checker has verified.

use crate::error::VmError;
use crate::ordered_value::OrderedValue;
use crate::stack::OperandStack;
use crate::value::{SharedList, SharedMap, SharedSet, Value, ValueLimit};
use carbide_types::CollectionFunction;

/// Applies built-in functions on collections.
///
/// Collections are persistent: every operation gives a new collection, and leaves every other copy of the old one as it
/// was. The arguments are taken off the stack, so a collection that nothing else holds is changed in place.
pub(crate) struct CollectionCall;

impl CollectionCall {
    /// Whether applying `function` can give a `VmError`: those that add to a collection can.
    pub(crate) const fn can_fail(function: CollectionFunction) -> bool {
        matches!(
            function,
            CollectionFunction::ListAppend
                | CollectionFunction::ListPrepend
                | CollectionFunction::ListConcat
                | CollectionFunction::MapInsert
                | CollectionFunction::SetInsert
        )
    }

    /// Replaces the arguments of `function`, which are on top of `stack`, by its result.
    ///
    /// # Errors
    ///
    /// If the result would hold more than `value_limit`.
    pub(crate) fn apply(
        function: CollectionFunction,
        stack: &mut OperandStack,
        value_limit: ValueLimit,
    ) -> Result<(), VmError> {
        let last: Value = stack.pop();
        let result: Value = match function {
            CollectionFunction::ListSize => Self::count(Self::list(last).len()),
            CollectionFunction::MapSize => Self::count(Self::map(last).len()),
            CollectionFunction::SetSize => Self::count(Self::set(last).len()),
            CollectionFunction::ListFirst => Self::option(Self::list(last).front()),
            CollectionFunction::ListLast => Self::option(Self::list(last).back()),
            CollectionFunction::ListGet => {
                let list: SharedList = Self::list(stack.pop());
                let position: Option<usize> = usize::try_from(Self::index(last)).ok();
                Self::option(position.and_then(|position: usize| list.get(position)))
            }
            CollectionFunction::MapGet => Self::option(Self::map(stack.pop()).get(&OrderedValue::new(last))),
            CollectionFunction::MapContains => {
                Value::Bool(Self::map(stack.pop()).contains_key(&OrderedValue::new(last)))
            }
            CollectionFunction::SetContains => Value::Bool(Self::set(stack.pop()).contains(&OrderedValue::new(last))),
            CollectionFunction::MapRemove => {
                let mut map: SharedMap = Self::map(stack.pop());
                map.remove(&OrderedValue::new(last));
                Value::Map(map)
            }
            CollectionFunction::SetRemove => {
                let mut set: SharedSet = Self::set(stack.pop());
                set.remove(&OrderedValue::new(last));
                Value::Set(set)
            }
            CollectionFunction::ListAppend => {
                let mut list: SharedList = Self::list(stack.pop());
                list.push_back(last);
                Value::List(list)
            }
            CollectionFunction::ListPrepend => {
                let mut list: SharedList = Self::list(stack.pop());
                list.push_front(last);
                Value::List(list)
            }
            CollectionFunction::ListConcat => {
                let mut list: SharedList = Self::list(stack.pop());
                let other: SharedList = Self::list(last);
                list.append(other);
                Value::List(list)
            }
            CollectionFunction::SetInsert => {
                let mut set: SharedSet = Self::set(stack.pop());
                set.insert(last);
                Value::Set(set)
            }
            CollectionFunction::MapInsert => {
                let key: Value = stack.pop();
                let mut map: SharedMap = Self::map(stack.pop());
                map.insert(key, last);
                Value::Map(map)
            }
        };
        stack.push(result.within(value_limit)?);
        Ok(())
    }

    fn list(value: Value) -> SharedList {
        match value {
            Value::List(list) => list,
            other => panic!("expected a list, found {other:?}"),
        }
    }

    fn set(value: Value) -> SharedSet {
        match value {
            Value::Set(set) => set,
            other => panic!("expected a set, found {other:?}"),
        }
    }

    fn map(value: Value) -> SharedMap {
        match value {
            Value::Map(map) => map,
            other => panic!("expected a map, found {other:?}"),
        }
    }

    fn index(value: Value) -> u64 {
        match value {
            Value::UInt(index) => index,
            other => panic!("expected an index, found {other:?}"),
        }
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
    use super::CollectionCall;
    use crate::error::VmError;
    use crate::program::StackLimit;
    use crate::stack::OperandStack;
    use crate::value::{SharedList, SharedMap, SharedSet, Value, ValueLimit};
    use carbide_types::CollectionFunction;

    impl Value {
        /// A list that holds as much as a value may. Its halves share their parts, so it is small.
        pub(crate) fn largest_list() -> Value {
            let mut list: SharedList = [Value::Void].into_iter().collect();
            for _ in 0..24 {
                list.append(list.clone());
            }
            assert!(Value::List(list.clone()).within(ValueLimit::default()).is_ok());
            Value::List(list)
        }
    }

    fn try_apply(function: CollectionFunction, arguments: Vec<Value>) -> Result<Value, VmError> {
        let mut stack: OperandStack = OperandStack::default();
        stack.prepare(StackLimit::new(arguments.len(), 1));
        arguments.into_iter().for_each(|argument: Value| stack.push(argument));
        CollectionCall::apply(function, &mut stack, ValueLimit::default())?;
        let result: Value = stack.pop();
        assert!(stack.is_empty());
        Ok(result)
    }

    fn apply(function: CollectionFunction, arguments: Vec<Value>) -> Value {
        try_apply(function, arguments).unwrap()
    }

    fn list(numbers: &[i64]) -> Value {
        Value::List(numbers.iter().copied().map(Value::Int).collect::<SharedList>())
    }

    fn set(numbers: &[i64]) -> Value {
        Value::Set(numbers.iter().copied().map(Value::Int).collect::<SharedSet>())
    }

    fn map(entries: &[(i64, i64)]) -> Value {
        Value::Map(
            entries
                .iter()
                .map(|&(key, value): &(i64, i64)| (Value::Int(key), Value::Int(value)))
                .collect::<SharedMap>(),
        )
    }

    #[test]
    fn test_size_of_each_collection() {
        for (function, collection, size) in [
            (CollectionFunction::ListSize, list(&[]), 0),
            (CollectionFunction::SetSize, set(&[4]), 1),
            (CollectionFunction::MapSize, map(&[(1, 2), (3, 4), (5, 6)]), 3),
        ] {
            assert_eq!(apply(function, vec![collection]), Value::UInt(size));
        }
    }

    #[test]
    fn test_lookups_give_an_option() {
        assert_eq!(apply(CollectionFunction::ListFirst, vec![list(&[])]), Value::none());
        assert_eq!(
            apply(CollectionFunction::ListFirst, vec![list(&[4, 5])]),
            Value::some(Value::Int(4))
        );
        assert_eq!(
            apply(CollectionFunction::ListLast, vec![list(&[4, 5])]),
            Value::some(Value::Int(5))
        );
        assert_eq!(
            apply(CollectionFunction::ListGet, vec![list(&[4, 5]), Value::UInt(1)]),
            Value::some(Value::Int(5))
        );
        for index in [2, u64::MAX] {
            assert_eq!(
                apply(CollectionFunction::ListGet, vec![list(&[4, 5]), Value::UInt(index)]),
                Value::none()
            );
        }
        assert_eq!(
            apply(CollectionFunction::MapGet, vec![map(&[(1, 2)]), Value::Int(1)]),
            Value::some(Value::Int(2))
        );
        assert_eq!(
            apply(CollectionFunction::MapGet, vec![map(&[]), Value::Int(1)]),
            Value::none()
        );
    }

    #[test]
    fn test_adding_to_collections() {
        assert_eq!(
            apply(CollectionFunction::ListAppend, vec![list(&[1]), Value::Int(2)]),
            list(&[1, 2])
        );
        assert_eq!(
            apply(CollectionFunction::ListPrepend, vec![list(&[1]), Value::Int(0)]),
            list(&[0, 1])
        );
        assert_eq!(
            apply(CollectionFunction::ListConcat, vec![list(&[1]), list(&[2, 3])]),
            list(&[1, 2, 3])
        );
        assert_eq!(
            apply(CollectionFunction::SetInsert, vec![set(&[2]), Value::Int(1)]),
            set(&[1, 2])
        );
        assert_eq!(
            apply(
                CollectionFunction::MapInsert,
                vec![map(&[(1, 2)]), Value::Int(1), Value::Int(3)]
            ),
            map(&[(1, 3)])
        );
    }

    #[test]
    fn test_a_collection_cannot_hold_more_than_a_value_may() {
        let one: Value = Value::List([Value::Void].into_iter().collect());
        for (function, arguments) in [
            (CollectionFunction::ListAppend, vec![Value::largest_list(), Value::Void]),
            (
                CollectionFunction::ListPrepend,
                vec![Value::largest_list(), Value::Void],
            ),
            (CollectionFunction::ListConcat, vec![Value::largest_list(), one]),
            (CollectionFunction::SetInsert, vec![set(&[]), Value::largest_list()]),
            (
                CollectionFunction::MapInsert,
                vec![map(&[]), Value::Int(1), Value::largest_list()],
            ),
        ] {
            assert!(CollectionCall::can_fail(function));
            let failure: Option<VmError> = try_apply(function, arguments).err();
            assert_eq!(
                failure,
                Some(VmError::ValueTooLarge(ValueLimit::default())),
                "{function}"
            );
        }
        let unchanged: Value = apply(CollectionFunction::ListConcat, vec![Value::largest_list(), list(&[])]);
        assert_eq!(
            apply(CollectionFunction::ListSize, vec![unchanged]),
            Value::UInt(1 << 24)
        );
    }

    #[test]
    fn test_removing_and_finding() {
        for (contains, remove, collection, without) in [
            (
                CollectionFunction::SetContains,
                CollectionFunction::SetRemove,
                set(&[1, 2]),
                set(&[2]),
            ),
            (
                CollectionFunction::MapContains,
                CollectionFunction::MapRemove,
                map(&[(1, 0), (2, 0)]),
                map(&[(2, 0)]),
            ),
        ] {
            assert_eq!(
                apply(contains, vec![collection.clone(), Value::Int(1)]),
                Value::Bool(true)
            );
            let removed: Value = apply(remove, vec![collection, Value::Int(1)]);
            assert_eq!(removed, without);
            assert_eq!(
                apply(contains, vec![removed.clone(), Value::Int(1)]),
                Value::Bool(false)
            );
            assert_eq!(apply(remove, vec![removed, Value::Int(9)]), without);
        }
    }

    #[test]
    #[should_panic(expected = "expected a list")]
    fn test_a_list_function_on_another_value_panics() {
        let _ = apply(CollectionFunction::ListFirst, vec![Value::Void]);
    }

    #[test]
    #[should_panic(expected = "expected a set")]
    fn test_inserting_an_element_into_another_value_panics() {
        let _ = apply(CollectionFunction::SetInsert, vec![Value::Void, Value::Void]);
    }

    #[test]
    #[should_panic(expected = "expected a map")]
    fn test_inserting_an_entry_into_another_value_panics() {
        let _ = apply(
            CollectionFunction::MapInsert,
            vec![Value::Void, Value::Void, Value::Void],
        );
    }

    #[test]
    #[should_panic(expected = "expected an index")]
    fn test_an_index_of_another_type_panics() {
        let _ = apply(CollectionFunction::ListGet, vec![list(&[]), Value::Void]);
    }
}

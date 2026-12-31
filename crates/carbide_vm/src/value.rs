use crate::error::VmError;
use crate::float_value::FloatValue;
use crate::ordered_value::OrderedValue;
use carbide_types::{LiteralValue, OptionVariant, VariantIndex};
use imbl::shared_ptr::DefaultSharedPtr;
use imbl::{ordmap, ordset, vector, OrdMap, OrdSet, Vector};
use sealed::PersistentCollection;
use smol_str::SmolStr;
use std::fmt::{Display, Formatter, Result as FmtResult};
use std::mem::{replace, take};
use std::ops::Deref;
use std::slice;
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
    Float(FloatValue),
    Char(char),
    String(SmolStr),
    /// The fields of a struct, in declaration order.
    Struct(SharedValueList),
    Enum {
        variant_index: VariantIndex,
        payload: SharedValueList,
    },
    List(SharedList),
    /// The keys and values of a map, in the order of the keys.
    Map(SharedMap),
    /// The elements of a set, in order.
    Set(SharedSet),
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

    #[must_use]
    pub const fn float(number: f64) -> Self {
        Self::Float(FloatValue::new(number))
    }

    /// `Option::None`.
    #[must_use]
    pub fn none() -> Self {
        Self::Enum {
            variant_index: OptionVariant::None.index(),
            payload: SharedValueList::default(),
        }
    }

    /// `Option::Some` of `value`.
    #[must_use]
    pub fn some(value: Self) -> Self {
        Self::Enum {
            variant_index: OptionVariant::Some.index(),
            payload: [value].into_iter().collect(),
        }
    }

    /// How many levels of values this one holds: none for a primitive value. It is an upper bound, because removing
    /// an element from a collection does not lower it.
    pub(crate) const fn depth(&self) -> u32 {
        match self {
            Self::Void
            | Self::Bool(_)
            | Self::Int(_)
            | Self::UInt(_)
            | Self::Int128(_)
            | Self::UInt128(_)
            | Self::Float(_)
            | Self::Char(_)
            | Self::String(_) => 0,
            Self::Struct(parts) | Self::Enum { payload: parts, .. } => parts.depth,
            Self::List(list) => list.depth,
            Self::Map(map) => map.depth,
            Self::Set(set) => set.depth,
        }
    }

    pub(crate) const fn size(&self) -> ValueSize {
        match self {
            Self::Void
            | Self::Bool(_)
            | Self::Int(_)
            | Self::UInt(_)
            | Self::Int128(_)
            | Self::UInt128(_)
            | Self::Float(_)
            | Self::Char(_)
            | Self::String(_) => ValueSize(0),
            Self::Struct(parts) | Self::Enum { payload: parts, .. } => parts.size,
            Self::List(list) => list.size,
            Self::Map(map) => map.size,
            Self::Set(set) => set.size,
        }
    }

    /// This value, unless it holds more than `limit`.
    ///
    /// # Errors
    ///
    /// If it does. Values share their parts, so one that holds very many takes little memory to make, and practically
    /// forever to walk.
    pub(crate) fn within(self, limit: ValueLimit) -> Result<Self, VmError> {
        if self.size() > limit.0 {
            return Err(VmError::ValueTooLarge(limit));
        }
        Ok(self)
    }

    /// Whether this value holds others: it is a struct, an enum value, or a collection.
    pub(crate) const fn is_compound(&self) -> bool {
        matches!(
            self,
            Self::Struct(_) | Self::Enum { .. } | Self::List(_) | Self::Map(_) | Self::Set(_)
        )
    }

    /// The values that this one holds, in order: fields, payload values, or elements, and for a map each key followed
    /// by its value. A primitive value holds none.
    pub(crate) fn elements(&self) -> Elements<'_> {
        match self {
            Self::Struct(parts) | Self::Enum { payload: parts, .. } => Elements::Parts(parts.iter()),
            Self::List(list) => Elements::List(Box::new(list.items.iter())),
            Self::Set(set) => Elements::Set(Box::new(set.items.iter())),
            Self::Map(map) => Elements::Map {
                entries: Box::new(map.items.iter()),
                value_of_last_key: None,
            },
            _ => Elements::Parts([].iter()),
        }
    }

    /// Tells what a compound value holds apart from what others hold. A primitive value, and a struct or enum value
    /// without parts, has no identity.
    pub(crate) fn contents_identity(&self) -> Option<ContentsIdentity> {
        let address: *const u8 = match self {
            Self::Struct(parts) | Self::Enum { payload: parts, .. } => Arc::as_ptr(parts.values.as_ref()?).cast(),
            Self::List(list) => Arc::as_ptr(&list.items).cast(),
            Self::Map(map) => Arc::as_ptr(&map.items).cast(),
            Self::Set(set) => Arc::as_ptr(&set.items).cast(),
            _ => return None,
        };
        Some(ContentsIdentity(address))
    }

    /// Moves the deeply nested values that this one holds to `deferred`, unless others share them.
    fn release(&mut self, deferred: &mut Vec<Value>) {
        match self {
            Self::Struct(parts) | Self::Enum { payload: parts, .. } => parts.release(deferred),
            Self::List(list) => list.release(deferred),
            Self::Map(map) => map.release(deferred),
            Self::Set(set) => set.release(deferred),
            _ => {}
        }
    }

    /// Drops `value` if that takes little recursion, and otherwise leaves it on `deferred`.
    fn drop_or_defer(value: Value, deferred: &mut Vec<Value>) {
        if value.depth() > DROP_RECURSION_LIMIT {
            deferred.push(value);
        }
    }

    /// Drops the values of `deferred` with a loop, so that nesting does not grow the call stack.
    fn drop_deferred(mut deferred: Vec<Value>) {
        while let Some(mut value) = deferred.pop() {
            value.release(&mut deferred);
        }
    }

    /// The `depth` of a value that holds `values`.
    fn depth_holding<'values>(values: impl Iterator<Item = &'values Value>) -> u32 {
        values.map(Value::depth).max().unwrap_or(0).saturating_add(1)
    }

    /// How many elements a list or set has, or entries a map.
    ///
    /// # Panics
    ///
    /// If this is not a collection.
    #[must_use]
    pub(crate) fn collection_length(&self) -> usize {
        match self {
            Self::List(list) => list.len(),
            Self::Map(map) => map.len(),
            Self::Set(set) => set.len(),
            other => panic!("expected a collection, found {other:?}"),
        }
    }

    /// # Panics
    ///
    /// If this is not a collection.
    #[must_use]
    pub(crate) fn is_empty_collection(&self) -> bool {
        self.collection_length() == 0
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
            LiteralValue::F32(value) => Self::float(f64::from(*value)),
            LiteralValue::F64(value) => Self::float(*value),
            LiteralValue::Char(value) => Self::Char(*value),
            LiteralValue::String(value) => Self::String(value.clone()),
        }
    }
}

/// How many values a value holds, those nested in it included. One that is held twice counts twice, so that this bounds
/// the time that it takes to walk the value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ValueSize(u32);

impl ValueSize {
    /// What `value` adds to the size of a value that holds it: itself, and what it holds.
    const fn of_held(value: &Value) -> Self {
        Self(value.size().0.saturating_add(1))
    }

    const fn plus(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }

    const fn minus(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }
}

/// The most values that a value may hold, those nested in it included, so that it can be walked in bounded time. It is
/// 2²⁴ unless a VM is given another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueLimit(ValueSize);

impl ValueLimit {
    /// The highest limit. Counting stops at `u32::MAX`, so a value that gets that far is over every limit.
    const MAXIMUM: u32 = u32::MAX - 1;

    /// A limit of `value_count` values, or `None` if that is more than a limit can be, which is 2³² - 2.
    #[must_use]
    pub const fn new(value_count: u32) -> Option<Self> {
        if value_count > Self::MAXIMUM {
            return None;
        }
        Some(Self(ValueSize(value_count)))
    }
}

impl Default for ValueLimit {
    fn default() -> Self {
        Self(ValueSize(1 << 24))
    }
}

impl Display for ValueLimit {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        self.0 .0.fmt(formatter)
    }
}

/// Where the parts of a compound value are. Two values with the same identity hold the very same parts. It means
/// something only while the values that it came from are borrowed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ContentsIdentity(*const u8);

/// How many levels of nesting are dropped by recursion, before what lies deeper is put aside for a loop.
const DROP_RECURSION_LIMIT: u32 = 32;

/// The values that a struct or enum value holds. They are shared, so copying a value never copies them.
///
/// A program can define any number of types that each hold the one before, so values can nest very deeply. Dropping
/// a value that nests deeper than `DROP_RECURSION_LIMIT` therefore continues with a loop. The loop needs an
/// allocation, which only values that nest deeper than the limit pay for.
#[derive(Debug, Clone, Default)]
pub struct SharedValueList {
    /// `None` if there are no values, so that an empty list needs no allocation.
    values: Option<Arc<[Value]>>,
    /// See `Value::depth`.
    depth: u32,
    /// See `Value::size`.
    size: ValueSize,
}

impl SharedValueList {
    fn release(&mut self, deferred: &mut Vec<Value>) {
        let Some(values): Option<&mut [Value]> = self.values.as_mut().and_then(Arc::get_mut) else {
            return;
        };
        for value in values {
            Value::drop_or_defer(replace(value, Value::Void), deferred);
        }
        // There is nothing deep left, so dropping the list now is a small matter.
        self.depth = 0;
    }
}

impl Drop for SharedValueList {
    fn drop(&mut self) {
        if self.depth > DROP_RECURSION_LIMIT {
            let mut deferred: Vec<Value> = Vec::new();
            self.release(&mut deferred);
            Value::drop_deferred(deferred);
        }
    }
}

impl Deref for SharedValueList {
    type Target = [Value];

    fn deref(&self) -> &[Value] {
        self.values.as_deref().unwrap_or_default()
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
        if collected.is_empty() {
            return Self::default();
        }
        Self {
            depth: Value::depth_holding(collected.iter()),
            size: collected
                .iter()
                .map(ValueSize::of_held)
                .fold(ValueSize::default(), ValueSize::plus),
            values: Some(collected),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PartialEq for SharedValueList {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

/// The values that a compound value holds, in the order that `Value::elements` describes.
///
/// The iterators of the collections are large, so they are boxed. That keeps this small, and walking the parts of a
/// struct or enum value allocates nothing.
pub(crate) enum Elements<'value> {
    Parts(slice::Iter<'value, Value>),
    List(Box<vector::Iter<'value, Value, DefaultSharedPtr>>),
    Set(Box<ordset::Iter<'value, OrderedValue, DefaultSharedPtr>>),
    Map {
        entries: Box<ordmap::Iter<'value, OrderedValue, Value, DefaultSharedPtr>>,
        /// The value that belongs to the key that was given last, until it has been given too.
        value_of_last_key: Option<&'value Value>,
    },
}

impl<'value> Iterator for Elements<'value> {
    type Item = &'value Value;

    fn next(&mut self) -> Option<&'value Value> {
        match self {
            Self::Parts(parts) => parts.next(),
            Self::List(elements) => elements.next(),
            Self::Set(elements) => elements.next().map(OrderedValue::value),
            Self::Map {
                entries,
                value_of_last_key,
            } => value_of_last_key.take().or_else(|| {
                let (key, value): (&OrderedValue, &Value) = entries.next()?;
                *value_of_last_key = Some(value);
                Some(key.value())
            }),
        }
    }
}

/// Only the collections that this module implements it for can be held by a `SharedCollection`, and nothing else can
/// call what it offers.
mod sealed {
    use super::Value;

    /// The persistent collections that values are made of.
    pub trait PersistentCollection: Clone + Default {
        /// Empties this collection, and moves the deeply nested values that it held to `deferred`.
        fn take_deep(&mut self, deferred: &mut Vec<Value>);
    }
}

impl PersistentCollection for Vector<Value> {
    fn take_deep(&mut self, deferred: &mut Vec<Value>) {
        for element in take(self) {
            Value::drop_or_defer(element, deferred);
        }
    }
}

impl PersistentCollection for OrdSet<OrderedValue> {
    fn take_deep(&mut self, deferred: &mut Vec<Value>) {
        for element in take(self) {
            Value::drop_or_defer(element.into_value(), deferred);
        }
    }
}

impl PersistentCollection for OrdMap<OrderedValue, Value> {
    fn take_deep(&mut self, deferred: &mut Vec<Value>) {
        for (key, value) in take(self) {
            Value::drop_or_defer(key.into_value(), deferred);
            Value::drop_or_defer(value, deferred);
        }
    }
}

/// A persistent collection that a value holds. Copying a value never copies it, and changing one copy leaves the others
/// as they were. It is dropped like a `SharedValueList`: without much recursion, however deeply it nests.
#[derive(Debug, Clone, Default)]
pub struct SharedCollection<Collection: PersistentCollection> {
    items: Arc<Collection>,
    /// See `Value::depth`.
    depth: u32,
    /// See `Value::size`.
    size: ValueSize,
}

pub type SharedList = SharedCollection<Vector<Value>>;
pub type SharedMap = SharedCollection<OrdMap<OrderedValue, Value>>;
pub type SharedSet = SharedCollection<OrdSet<OrderedValue>>;

impl<Collection: PersistentCollection> SharedCollection<Collection> {
    /// Changes the collection with `change`, which may add values that nest as deeply as `added_depth`. A collection
    /// that is shared is copied first, which is cheap because the copies share their structure.
    fn change<Output>(&mut self, added_depth: u32, change: impl FnOnce(&mut Collection) -> Output) -> Output {
        self.depth = self.depth.max(added_depth.saturating_add(1));
        change(Arc::make_mut(&mut self.items))
    }

    /// Takes `removed`, which is no longer held, out of the size.
    fn forget(&mut self, removed: Option<&Value>) {
        if let Some(removed) = removed {
            self.size = self.size.minus(ValueSize::of_held(removed));
        }
    }

    fn release(&mut self, deferred: &mut Vec<Value>) {
        if let Some(items) = Arc::get_mut(&mut self.items) {
            items.take_deep(deferred);
            self.depth = 0;
        }
    }
}

impl<Collection: PersistentCollection> Drop for SharedCollection<Collection> {
    fn drop(&mut self) {
        if self.depth > DROP_RECURSION_LIMIT {
            let mut deferred: Vec<Value> = Vec::new();
            self.release(&mut deferred);
            Value::drop_deferred(deferred);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl<Collection: PersistentCollection + PartialEq> PartialEq for SharedCollection<Collection> {
    fn eq(&self, other: &Self) -> bool {
        self.items == other.items
    }
}

impl SharedList {
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    pub(crate) fn front(&self) -> Option<&Value> {
        self.items.front()
    }

    pub(crate) fn back(&self) -> Option<&Value> {
        self.items.back()
    }

    pub(crate) fn get(&self, position: usize) -> Option<&Value> {
        self.items.get(position)
    }

    pub(crate) fn push_back(&mut self, element: Value) {
        self.size = self.size.plus(ValueSize::of_held(&element));
        self.change(element.depth(), |list: &mut Vector<Value>| list.push_back(element));
    }

    pub(crate) fn push_front(&mut self, element: Value) {
        self.size = self.size.plus(ValueSize::of_held(&element));
        self.change(element.depth(), |list: &mut Vector<Value>| list.push_front(element));
    }

    pub(crate) fn append(&mut self, mut other: Self) {
        let other_elements: Vector<Value> = take(Arc::make_mut(&mut other.items));
        self.size = self.size.plus(other.size);
        // The elements of `other` are one level below it.
        self.change(other.depth.saturating_sub(1), |list: &mut Vector<Value>| {
            list.append(other_elements);
        });
    }

    pub(crate) fn pop_front(&mut self) -> Option<Value> {
        let removed: Option<Value> = self.change(0, Vector::pop_front);
        self.forget(removed.as_ref());
        removed
    }
}

impl SharedSet {
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    pub(crate) fn contains(&self, element: &OrderedValue) -> bool {
        self.items.contains(element)
    }

    pub(crate) fn insert(&mut self, element: Value) {
        let added: ValueSize = ValueSize::of_held(&element);
        let replaced: Option<OrderedValue> = self.change(element.depth(), |set: &mut OrdSet<OrderedValue>| {
            set.insert(OrderedValue::new(element))
        });
        self.forget(replaced.as_ref().map(OrderedValue::value));
        self.size = self.size.plus(added);
    }

    pub(crate) fn remove(&mut self, element: &OrderedValue) {
        let removed: Option<OrderedValue> = self.change(0, |set: &mut OrdSet<OrderedValue>| set.remove(element));
        self.forget(removed.as_ref().map(OrderedValue::value));
    }

    pub(crate) fn pop_first(&mut self) -> Option<Value> {
        let removed: Option<OrderedValue> = self.change(0, OrdSet::remove_min);
        self.forget(removed.as_ref().map(OrderedValue::value));
        removed.map(OrderedValue::into_value)
    }
}

impl SharedMap {
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    pub(crate) fn get(&self, key: &OrderedValue) -> Option<&Value> {
        self.items.get(key)
    }

    pub(crate) fn contains_key(&self, key: &OrderedValue) -> bool {
        self.items.contains_key(key)
    }

    pub(crate) fn insert(&mut self, key: Value, value: Value) {
        let added_depth: u32 = key.depth().max(value.depth());
        let (key_size, value_size): (ValueSize, ValueSize) = (ValueSize::of_held(&key), ValueSize::of_held(&value));
        let replaced: Option<Value> = self.change(added_depth, |map: &mut OrdMap<OrderedValue, Value>| {
            map.insert(OrderedValue::new(key), value)
        });
        // The key of a replaced value equals the new one, so it is of the same size.
        if replaced.is_some() {
            self.forget(replaced.as_ref());
        } else {
            self.size = self.size.plus(key_size);
        }
        self.size = self.size.plus(value_size);
    }

    pub(crate) fn remove(&mut self, key: &OrderedValue) {
        let removed: Option<(OrderedValue, Value)> =
            self.change(0, |map: &mut OrdMap<OrderedValue, Value>| map.remove_with_key(key));
        if let Some((key, value)) = &removed {
            self.forget(Some(key.value()));
            self.forget(Some(value));
        }
    }

    /// Removes the entry with the first key, and gives its key and value.
    pub(crate) fn pop_first(&mut self) -> Option<(Value, Value)> {
        let (key, value): (OrderedValue, Value) = self.items.get_min().cloned()?;
        self.remove(&key);
        Some((key.into_value(), value))
    }
}

impl FromIterator<Value> for SharedList {
    fn from_iter<Values: IntoIterator<Item = Value>>(values: Values) -> Self {
        let mut list: Self = Self::default();
        values.into_iter().for_each(|value: Value| list.push_back(value));
        list
    }
}

impl FromIterator<Value> for SharedSet {
    fn from_iter<Values: IntoIterator<Item = Value>>(values: Values) -> Self {
        let mut set: Self = Self::default();
        values.into_iter().for_each(|value: Value| set.insert(value));
        set
    }
}

impl FromIterator<(Value, Value)> for SharedMap {
    fn from_iter<Entries: IntoIterator<Item = (Value, Value)>>(entries: Entries) -> Self {
        let mut map: Self = Self::default();
        entries
            .into_iter()
            .for_each(|(key, value): (Value, Value)| map.insert(key, value));
        map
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
        assert!(without_values.values.is_none());
        // The length of this iterator is not known before it has been used up.
        let filtered = |values: Vec<Value>, keep: bool| -> SharedValueList {
            values.into_iter().filter(|_: &Value| keep).collect()
        };
        assert!(filtered(Vec::new(), true).values.is_none());
        assert!(filtered(vec![Value::Void], false).values.is_none());
        assert_eq!(*filtered(vec![Value::Void], true), [Value::Void]);
    }

    impl SharedValueList {
        /// A list whose first value holds a list, and so on, `levels` deep.
        fn nested(levels: u32) -> SharedValueList {
            let mut parts: SharedValueList = [Value::Int(1)].into_iter().collect();
            for _ in 0..levels {
                parts = [Value::Struct(parts), Value::Int(2)].into_iter().collect();
            }
            parts
        }
    }

    #[test]
    fn test_a_value_limit_has_a_highest_value() {
        assert_eq!(ValueLimit::default().to_string(), "16777216");
        assert!(ValueLimit::new(0).is_some());
        assert!(ValueLimit::new(ValueLimit::MAXIMUM).is_some());
        assert_eq!(ValueLimit::new(ValueLimit::MAXIMUM + 1), None);
    }

    #[test]
    fn test_the_size_of_a_value_counts_all_that_it_holds() {
        assert_eq!(Value::Int(1).size(), ValueSize(0));
        let pair: Value = Value::structure(vec![Value::Int(1), Value::Int(2)]);
        assert_eq!(pair.size(), ValueSize(2));
        assert_eq!(Value::structure(vec![pair.clone(), pair]).size(), ValueSize(6));
    }

    #[test]
    fn test_the_size_of_a_collection_follows_what_is_added_and_removed() {
        let pair = |number: i64| Value::structure(vec![Value::Int(number), Value::Int(number)]);
        let mut list: SharedList = [pair(1), Value::Int(2)].into_iter().collect();
        assert_eq!(list.size, ValueSize(4));
        list.push_front(Value::Int(0));
        list.append([pair(3)].into_iter().collect());
        assert_eq!(list.size, ValueSize(8));
        list.pop_front();
        list.pop_front();
        assert_eq!(list.size, ValueSize(4));

        let mut set: SharedSet = [pair(1), pair(2), pair(1)].into_iter().collect();
        assert_eq!(set.size, ValueSize(6));
        set.remove(&OrderedValue::new(pair(2)));
        set.remove(&OrderedValue::new(pair(9)));
        assert_eq!(set.size, ValueSize(3));
        set.pop_first();
        assert_eq!(set.size, ValueSize(0));

        let mut map: SharedMap = [(pair(1), pair(2)), (pair(3), Value::Void)].into_iter().collect();
        assert_eq!(map.size, ValueSize(10));
        map.insert(pair(1), Value::Void);
        assert_eq!(map.size, ValueSize(8));
        map.remove(&OrderedValue::new(pair(1)));
        map.remove(&OrderedValue::new(pair(9)));
        assert_eq!(map.size, ValueSize(4));
        map.pop_first();
        assert_eq!(map.size, ValueSize(0));
    }

    #[test]
    fn test_the_depth_of_a_value_counts_the_levels_that_it_holds() {
        assert_eq!(Value::Int(1).depth(), 0);
        assert_eq!(Value::structure(Vec::new()).depth(), 0);
        assert_eq!(Value::Struct(SharedValueList::nested(3)).depth(), 4);
        assert_eq!(Value::none().depth(), 0);
        assert_eq!(Value::some(Value::Int(1)).depth(), 1);
        assert_eq!(Value::List(SharedList::default()).depth(), 0);
        let list: SharedList = [Value::some(Value::Int(1))].into_iter().collect();
        assert_eq!(Value::List(list.clone()).depth(), 2);
        let set: SharedSet = [Value::List(list.clone())].into_iter().collect();
        assert_eq!(Value::Set(set).depth(), 3);
        let map: SharedMap = [(Value::Int(1), Value::List(list))].into_iter().collect();
        assert_eq!(Value::Map(map).depth(), 3);
    }

    #[test]
    fn test_only_values_nested_beyond_the_limit_are_deferred() {
        for (levels, deferred_count) in [(DROP_RECURSION_LIMIT - 1, 0), (DROP_RECURSION_LIMIT, 1)] {
            let mut value: Value = Value::structure(vec![Value::Struct(SharedValueList::nested(levels))]);
            let mut deferred: Vec<Value> = Vec::new();
            value.release(&mut deferred);
            assert_eq!(deferred.len(), deferred_count, "{levels}");
        }
    }

    #[test]
    fn test_releasing_a_primitive_value_defers_nothing() {
        let mut deferred: Vec<Value> = Vec::new();
        Value::Int(1).release(&mut deferred);
        assert!(deferred.is_empty());
    }

    /// Wraps a value `levels` times in each kind of collection, a struct, and an `Option` in turn.
    fn deeply_nested_collections(levels: usize) -> Value {
        (0..levels).fold(Value::Int(0), |value: Value, level: usize| match level % 5 {
            0 => Value::List([value].into_iter().collect()),
            1 => Value::Set([value].into_iter().collect()),
            2 => Value::Map([(value, Value::Void)].into_iter().collect()),
            3 => Value::Map([(Value::Void, value)].into_iter().collect()),
            _ => Value::some(value),
        })
    }

    #[test]
    fn test_deeply_nested_collections_are_dropped_without_recursion() {
        drop(deeply_nested_collections(200_000));
    }

    #[test]
    fn test_deeply_nested_collections_that_are_shared_are_dropped_without_recursion() {
        let value: Value = deeply_nested_collections(200_000);
        let pair: Value = Value::structure(vec![value.clone(), value]);
        let copy: Value = pair.clone();
        drop(pair);
        drop(copy);
    }

    #[test]
    fn test_changing_a_shared_collection_leaves_the_other_copy_alone() {
        let original: SharedList = [Value::Int(1)].into_iter().collect();
        let mut extended: SharedList = original.clone();
        extended.push_back(Value::Int(2));
        extended.push_front(Value::Int(0));
        assert_eq!(original.len(), 1);
        assert_eq!(extended.len(), 3);
    }

    #[test]
    fn test_appending_a_list_keeps_count_of_how_deep_its_elements_are() {
        let mut list: SharedList = [Value::Int(1)].into_iter().collect();
        list.append([Value::some(Value::Int(2))].into_iter().collect());
        assert_eq!(list.len(), 2);
        assert_eq!(list.depth, 2);
    }

    #[test]
    fn test_the_first_element_is_taken_from_each_collection_in_order() {
        let mut list: SharedList = [Value::Int(2), Value::Int(1)].into_iter().collect();
        assert_eq!(list.pop_front(), Some(Value::Int(2)));
        let mut set: SharedSet = [Value::Int(2), Value::Int(1)].into_iter().collect();
        assert_eq!(set.pop_first(), Some(Value::Int(1)));
        let mut map: SharedMap = [(Value::Int(2), Value::Void), (Value::Int(1), Value::Bool(true))]
            .into_iter()
            .collect();
        assert_eq!(map.pop_first(), Some((Value::Int(1), Value::Bool(true))));
        assert_eq!(map.pop_first(), Some((Value::Int(2), Value::Void)));
        assert_eq!(map.pop_first(), None);
    }

    #[test]
    fn test_only_one_and_the_same_compound_value_has_one_identity() {
        for value in [
            Value::structure(vec![Value::Int(1)]),
            Value::some(Value::Int(1)),
            Value::List(SharedList::default()),
            Value::Map(SharedMap::default()),
            Value::Set(SharedSet::default()),
        ] {
            assert!(value.contents_identity().is_some());
            assert_eq!(value.contents_identity(), value.clone().contents_identity());
        }
        let first: Value = Value::structure(vec![Value::Int(1)]);
        let second: Value = Value::structure(vec![Value::Int(1)]);
        assert_ne!(first.contents_identity(), second.contents_identity());
        assert_eq!(Value::structure(Vec::new()).contents_identity(), None);
        assert_eq!(Value::Int(1).contents_identity(), None);
    }

    #[test]
    fn test_primitive_values_hold_no_elements() {
        assert_eq!(Value::Int(1).elements().count(), 0);
        assert!(!Value::Int(1).is_compound());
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

    #[test]
    #[should_panic(expected = "expected a collection")]
    fn test_only_a_collection_can_be_empty() {
        let _ = Value::Void.is_empty_collection();
    }

    #[test]
    fn test_releasing_a_shared_collection_leaves_it_alone() {
        let list: SharedList = [Value::some(Value::Int(1))].into_iter().collect();
        let mut copy: SharedList = list.clone();
        let mut deferred: Vec<Value> = Vec::new();
        copy.release(&mut deferred);
        assert!(deferred.is_empty());
        assert_eq!(list.len(), 1);
        assert_eq!(copy.depth, 2);
    }
}

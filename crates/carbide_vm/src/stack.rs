use crate::address::{FrameBase, LocalSlot};
use crate::program::{FrameLayout, StackLimit};
use crate::value::{SharedValueList, Value};
use carbide_types::Arity;

/// The operand stack. It holds the locals of every active call, each call's locals directly below its temporaries.
#[derive(Debug, Default)]
pub(crate) struct OperandStack {
    values: Vec<Value>,
    /// The most values that the running program says it needs. Debug builds verify that it keeps to this.
    limit: StackLimit,
}

impl OperandStack {
    pub(crate) fn clear(&mut self) {
        self.values.clear();
    }

    /// Makes room in the empty stack for `limit` values.
    pub(crate) fn prepare(&mut self, limit: StackLimit) {
        limit.reserve_values(&mut self.values);
        self.limit = limit;
    }

    pub(crate) fn push(&mut self, value: Value) {
        debug_assert!(
            self.limit.allows_another_value(self.values.len()),
            "the operand stack exceeds its limit"
        );
        self.values.push(value);
    }

    pub(crate) fn pop(&mut self) -> Value {
        self.values.pop().expect("the operand stack is not empty")
    }

    /// Replaces the `count` values on top by the parts that hold them, in the order in which they were pushed.
    pub(crate) fn pop_parts(&mut self, count: Arity) -> SharedValueList {
        self.values.drain(count.taken_from(self.values.len())..).collect()
    }

    /// Makes the values on top, one for each parameter, the first locals of a frame, and gives where it starts.
    pub(crate) fn open_frame(&mut self, layout: FrameLayout) -> FrameBase {
        let base: FrameBase = FrameBase::at(layout.parameter_count().taken_from(self.values.len()));
        for _ in 0..layout.variable_count() {
            self.push(Value::Void);
        }
        base
    }

    /// Removes the frame at `base`, with its temporaries.
    pub(crate) fn close_frame(&mut self, base: FrameBase) {
        base.remove_from(&mut self.values);
    }

    pub(crate) fn local(&self, base: FrameBase, slot: LocalSlot) -> &Value {
        slot.select(&self.values, base)
    }

    pub(crate) fn set_local(&mut self, base: FrameBase, slot: LocalSlot, value: Value) {
        *slot.select_mut(&mut self.values, base) = value;
    }

    pub(crate) fn local_mut(&mut self, base: FrameBase, slot: LocalSlot) -> &mut Value {
        slot.select_mut(&mut self.values, base)
    }

    pub(crate) fn top(&self) -> &Value {
        self.values.last().expect("the operand stack is not empty")
    }

    #[cfg(test)]
    pub(crate) const fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    #[cfg(test)]
    pub(crate) const fn capacity(&self) -> usize {
        self.values.capacity()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_a_frame_starts_at_its_first_argument() {
        let mut stack: OperandStack = OperandStack::default();
        stack.prepare(StackLimit::new(4, 1));
        stack.push(Value::Int(1));
        stack.push(Value::Int(2));
        let base: FrameBase = stack.open_frame(
            FrameLayout::of_parameters(Arity::ONE).with_locals_before(LocalSlot::FIRST.next().next().next()),
        );
        assert_eq!(base, FrameBase::at(1));
        assert_eq!(stack.local(base, LocalSlot::FIRST), &Value::Int(2));
        assert_eq!(stack.local(base, LocalSlot::FIRST.next()), &Value::Void);
        stack.close_frame(base);
        assert_eq!(stack.top(), &Value::Int(1));
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "exceeds its limit")]
    fn test_pushing_beyond_the_limit_panics_in_debug_builds() {
        let mut stack: OperandStack = OperandStack::default();
        stack.prepare(StackLimit::new(0, 1));
        stack.push(Value::Void);
    }
}

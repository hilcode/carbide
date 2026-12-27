use crate::address::{FrameBase, InstructionAddress};
use crate::program::StackLimit;

/// One active function call.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CallFrame {
    /// Where to continue in the caller once this call returns.
    return_address: InstructionAddress,
    /// Where the locals of the call are on the operand stack.
    locals_base: FrameBase,
}

impl CallFrame {
    #[must_use]
    pub(crate) const fn new(return_address: InstructionAddress, locals_base: FrameBase) -> Self {
        Self {
            return_address,
            locals_base,
        }
    }

    #[must_use]
    pub(crate) const fn return_address(self) -> InstructionAddress {
        self.return_address
    }

    #[must_use]
    pub(crate) const fn locals_base(self) -> FrameBase {
        self.locals_base
    }
}

/// The call stack. It holds a frame for every active call, the running one on top.
#[derive(Debug, Default)]
pub(crate) struct CallStack {
    frames: Vec<CallFrame>,
    /// The most calls that the running program says are active at once. Debug builds verify that it keeps to this.
    limit: StackLimit,
}

impl CallStack {
    pub(crate) fn clear(&mut self) {
        self.frames.clear();
    }

    /// Makes room in the empty stack for `limit` calls.
    pub(crate) fn prepare(&mut self, limit: StackLimit) {
        limit.reserve_frames(&mut self.frames);
        self.limit = limit;
    }

    pub(crate) fn push(&mut self, frame: CallFrame) {
        debug_assert!(
            self.limit.allows_another_call(self.frames.len()),
            "the call stack exceeds its limit"
        );
        self.frames.push(frame);
    }

    pub(crate) fn pop(&mut self) -> CallFrame {
        self.frames.pop().expect("the call stack is not empty")
    }

    /// The frame of the running call, or `None` if no call is active.
    #[must_use]
    pub(crate) fn top(&self) -> Option<CallFrame> {
        self.frames.last().copied()
    }

    #[cfg(test)]
    pub(crate) const fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    #[cfg(test)]
    pub(crate) const fn capacity(&self) -> usize {
        self.frames.capacity()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl CallFrame {
        /// A frame whose locals start at `position`.
        fn at(position: usize) -> Self {
            Self::new(InstructionAddress::at(position), FrameBase::at(position))
        }
    }

    #[test]
    fn test_calls_return_in_the_reverse_of_the_order_in_which_they_started() {
        let mut stack: CallStack = CallStack::default();
        stack.prepare(StackLimit::new(0, 3));
        assert!(stack.top().is_none());
        for position in [1, 2, 3] {
            stack.push(CallFrame::at(position));
        }
        for position in [3, 2, 1] {
            assert_eq!(stack.top().map(CallFrame::locals_base), Some(FrameBase::at(position)));
            assert_eq!(stack.pop().return_address(), InstructionAddress::at(position));
        }
        assert!(stack.is_empty());
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "the call stack exceeds its limit")]
    fn test_calling_beyond_the_limit_panics_in_debug_builds() {
        let mut stack: CallStack = CallStack::default();
        stack.prepare(StackLimit::new(0, 0));
        stack.push(CallFrame::at(0));
    }
}

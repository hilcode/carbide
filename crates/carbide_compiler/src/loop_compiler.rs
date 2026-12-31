use crate::emitter::Emitter;
use crate::local_scope::LocalScope;
use carbide_vm::{JumpKind, LocalSlot, LoopStart, OpenJump};

/// What an element of the collection that a loop walks is.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ElementShape {
    /// An element of a list or set.
    Element,
    /// The key and value of an entry of a map.
    Entry,
}

/// The loop of a `map` or `fold`. It keeps the elements that are still to be walked in a slot, takes them from it one
/// by one, and ends when there are none left. Between `start` and `finish` the caller applies the function.
pub(crate) struct LoopCompiler<'function> {
    remaining: LocalSlot,
    start: LoopStart<'function>,
    exit: OpenJump<'function>,
}

impl<'function> LoopCompiler<'function> {
    /// Moves the collection, which is on the stack, into a slot. What `emit_below` pushes stays below the element,
    /// which is pushed last.
    pub(crate) fn start(
        emitter: &mut Emitter<'_, 'function>,
        scope: &mut LocalScope<'_>,
        element_shape: ElementShape,
        emit_below: impl FnOnce(&mut Emitter<'_, 'function>),
    ) -> Self {
        let remaining: LocalSlot = scope.reserve();
        emitter.set_local(remaining);
        emit_below(emitter);
        let start: LoopStart<'function> = emitter.start_loop();
        emitter.get_local(remaining);
        let exit: OpenJump<'function> = emitter.jump(JumpKind::IfEmpty);
        match element_shape {
            ElementShape::Element => emitter.take_first_element(remaining),
            ElementShape::Entry => emitter.take_first_entry(remaining),
        }
        Self { remaining, start, exit }
    }

    /// Repeats the loop, after which the stack holds what it did before the element was taken.
    pub(crate) fn finish(self, emitter: &mut Emitter<'_, 'function>, scope: &mut LocalScope<'_>) {
        emitter.jump_back(self.start);
        emitter.land_here(self.exit);
        scope.release_from(self.remaining);
    }
}

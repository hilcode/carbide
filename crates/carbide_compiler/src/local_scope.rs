use carbide_ast::VariableName;
use carbide_types::Arity;
use carbide_vm::{FrameLayout, LocalSlot};
use std::collections::HashMap;

/// The local variables of the function that is being compiled: which names are in scope, and which slots are in use.
/// Slots are used like a stack, following the scopes.
pub(crate) struct LocalScope<'module> {
    slots: HashMap<&'module VariableName, LocalSlot>,
    /// The first slot that is not in use.
    next_slot: LocalSlot,
    /// The slot after the last one that has ever been in use.
    local_end: LocalSlot,
}

impl<'module> LocalScope<'module> {
    pub(crate) fn new() -> Self {
        Self {
            slots: HashMap::new(),
            next_slot: LocalSlot::FIRST,
            local_end: LocalSlot::FIRST,
        }
    }

    /// Takes a slot into use, without a name.
    pub(crate) fn reserve(&mut self) -> LocalSlot {
        let slot: LocalSlot = self.next_slot;
        self.next_slot = slot.next();
        self.local_end = self.local_end.max(self.next_slot);
        slot
    }

    /// Takes a slot into use for the variable `name`.
    pub(crate) fn declare(&mut self, name: &'module VariableName) -> LocalSlot {
        let slot: LocalSlot = self.reserve();
        self.alias(name, slot);
        slot
    }

    /// Lets `name` stand for what is in `slot`, which is in use already.
    pub(crate) fn alias(&mut self, name: &'module VariableName, slot: LocalSlot) {
        self.slots.insert(name, slot);
    }

    pub(crate) fn slot_of(&self, name: &VariableName) -> LocalSlot {
        self.slots[name]
    }

    #[cfg(test)]
    pub(crate) fn is_in_scope(&self, name: &VariableName) -> bool {
        self.slots.contains_key(name)
    }

    /// Takes `name` out of scope, and leaves its slot in use.
    pub(crate) fn forget(&mut self, name: &VariableName) {
        self.slots.remove(name);
    }

    /// Takes `name`, which was declared, out of scope, and frees its slot and those after it.
    pub(crate) fn end_declaration(&mut self, name: &VariableName) {
        let slot: LocalSlot = self.slots.remove(name).expect("the name was declared");
        self.release_from(slot);
    }

    /// Frees `slot` and those after it.
    pub(crate) fn release_from(&mut self, slot: LocalSlot) {
        self.next_slot = slot;
    }

    /// Frees the slots after `slot`.
    pub(crate) fn release_after(&mut self, slot: LocalSlot) {
        self.release_from(slot.next());
    }

    /// The frame that the function needs, given that its first `parameter_count` locals are its parameters.
    pub(crate) fn frame_layout(&self, parameter_count: Arity) -> FrameLayout {
        FrameLayout::of_parameters(parameter_count).with_locals_before(self.local_end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use carbide_vm::StackLimit;

    impl LocalScope<'_> {
        fn variable(text: &str) -> VariableName {
            VariableName::new(text).unwrap()
        }

        /// Whether the frame of a function with `parameter_count` parameters has room for exactly `local_count` locals.
        fn has_locals(&self, parameter_count: Arity, local_count: usize) -> bool {
            StackLimit::OF_ONE_CALL.above_locals(self.frame_layout(parameter_count)) == StackLimit::new(local_count, 1)
        }
    }

    #[test]
    fn test_the_frame_has_room_for_the_most_slots_that_were_in_use_at_once() {
        let mut scope: LocalScope<'_> = LocalScope::new();
        assert!(scope.has_locals(Arity::NONE, 0));
        let first: LocalSlot = scope.reserve();
        assert!(scope.has_locals(Arity::ONE, 1));
        scope.reserve();
        scope.reserve();
        scope.release_from(first);
        scope.reserve();
        assert!(scope.has_locals(Arity::ONE, 3));
    }

    #[test]
    fn test_the_end_of_a_declaration_frees_its_slot_for_the_next() {
        let (outer, inner, later): (VariableName, VariableName, VariableName) = (
            LocalScope::variable("outer"),
            LocalScope::variable("inner"),
            LocalScope::variable("later"),
        );
        let mut scope: LocalScope<'_> = LocalScope::new();
        let outer_slot: LocalSlot = scope.declare(&outer);
        let inner_slot: LocalSlot = scope.declare(&inner);
        assert_eq!((outer_slot, inner_slot), (LocalSlot::FIRST, LocalSlot::FIRST.next()));
        scope.end_declaration(&inner);
        assert!(!scope.is_in_scope(&inner));
        assert_eq!(scope.declare(&later), inner_slot);
        assert_eq!(scope.slot_of(&outer), outer_slot);
    }

    #[test]
    fn test_releasing_after_a_slot_keeps_it_in_use() {
        let mut scope: LocalScope<'_> = LocalScope::new();
        let kept: LocalSlot = scope.reserve();
        scope.reserve();
        scope.reserve();
        scope.release_after(kept);
        assert_eq!(scope.reserve(), kept.next());
    }

    #[test]
    fn test_an_alias_takes_no_slot_and_forgetting_it_frees_none() {
        let (declared, alias): (VariableName, VariableName) =
            (LocalScope::variable("declared"), LocalScope::variable("alias"));
        let mut scope: LocalScope<'_> = LocalScope::new();
        let slot: LocalSlot = scope.declare(&declared);
        scope.alias(&alias, slot);
        assert_eq!(scope.slot_of(&alias), slot);
        scope.forget(&alias);
        assert!(!scope.is_in_scope(&alias));
        assert_eq!(scope.slot_of(&declared), slot);
        assert_eq!(scope.reserve(), slot.next());
    }
}

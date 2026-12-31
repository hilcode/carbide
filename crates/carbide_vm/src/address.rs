//! The numbers that instructions refer to things by. None of them hands out its value: each one offers what is done
//! with it.

use carbide_types::Arity;

/// Where an instruction sits in a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct InstructionAddress(u32);

impl InstructionAddress {
    pub(crate) const START: Self = Self(0);

    /// The address of the instruction at `position` in a program.
    ///
    /// # Panics
    ///
    /// If `position` is 2^32 or more.
    #[must_use]
    pub(crate) fn at(position: usize) -> Self {
        Self(u32::try_from(position).expect("a program has fewer than 2^32 instructions"))
    }

    /// The address of the instruction after this one.
    #[must_use]
    pub(crate) const fn next(self) -> Self {
        Self(self.0 + 1)
    }

    /// Where a jump lands that is taken when this is the address of the instruction after it.
    #[must_use]
    pub(crate) const fn offset_by(self, offset: JumpOffset) -> Self {
        Self(self.0 + offset.0)
    }

    /// The offset of a jump at this address that lands on `target`, which comes after it.
    #[must_use]
    pub(crate) const fn offset_to(self, target: Self) -> JumpOffset {
        JumpOffset(target.0 - self.0 - 1)
    }

    /// Where a backward jump lands that is taken when this is the address of the instruction after it.
    #[must_use]
    pub(crate) const fn offset_back_by(self, offset: JumpOffset) -> Self {
        Self(self.0 - offset.0)
    }

    /// The offset of a backward jump at this address that lands on `target`, which does not come after it.
    #[must_use]
    pub(crate) const fn offset_back_to(self, target: Self) -> JumpOffset {
        JumpOffset(self.0 + 1 - target.0)
    }

    /// The instruction of `instructions` at this address.
    #[must_use]
    pub(crate) fn select<Instruction>(self, instructions: &[Instruction]) -> &Instruction {
        &instructions[self.0 as usize]
    }

    #[must_use]
    pub(crate) fn select_mut<Instruction>(self, instructions: &mut [Instruction]) -> &mut Instruction {
        &mut instructions[self.0 as usize]
    }
}

/// How many instructions a jump skips, forward or, to repeat a loop, backward.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JumpOffset(u32);

impl JumpOffset {
    /// The offset of a jump whose target is not known yet.
    pub(crate) const UNKNOWN: Self = Self(0);
}

/// One of the local variables of a function. The parameters are the first ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LocalSlot(u32);

impl LocalSlot {
    pub const FIRST: Self = Self(0);

    /// The slot after this one.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0 + 1)
    }

    /// The slot after those of the parameters.
    #[must_use]
    pub(crate) const fn after_parameters(parameter_count: Arity) -> Self {
        Self(parameter_count.added_to(Self::FIRST.0))
    }

    /// How many of the slots before this one do not hold a parameter.
    ///
    /// # Panics
    ///
    /// If there are fewer slots before this one than parameters.
    #[must_use]
    pub(crate) const fn variables_before(self, parameter_count: Arity) -> usize {
        parameter_count.taken_from(self.0 as usize)
    }

    /// How many values there are once one is added to `value_count` for each slot before this one.
    #[must_use]
    pub(crate) const fn slots_before_added_to(self, value_count: usize) -> usize {
        value_count + self.0 as usize
    }

    /// The value of `values` in this slot of the frame at `base`.
    #[must_use]
    pub(crate) fn select<Item>(self, values: &[Item], base: FrameBase) -> &Item {
        &values[base.0 + self.0 as usize]
    }

    #[must_use]
    pub(crate) fn select_mut<Item>(self, values: &mut [Item], base: FrameBase) -> &mut Item {
        &mut values[base.0 + self.0 as usize]
    }
}

/// Where on the operand stack the frame of a call starts, which is where its first local is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FrameBase(usize);

impl FrameBase {
    /// The base of a frame whose first local is at `position` on the stack.
    #[must_use]
    pub(crate) const fn at(position: usize) -> Self {
        Self(position)
    }

    /// Removes this frame, and everything above it, from `values`.
    pub(crate) fn remove_from<Item>(self, values: &mut Vec<Item>) {
        values.truncate(self.0);
    }
}

/// Defines the index of one kind of item of a program. Items are numbered in the order in which they are added.
macro_rules! define_table_index {
    ($(#[$documentation:meta])* $name:ident) => {
        $(#[$documentation])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct $name(u32);

        impl $name {
            /// The index of the item that is added to `table` next.
            #[must_use]
            pub(crate) fn next_in<Item>(table: &[Item]) -> Self {
                Self(u32::try_from(table.len()).expect("a program has fewer than 2^32 items of one kind"))
            }

            #[must_use]
            pub(crate) fn select<Item>(self, table: &[Item]) -> &Item {
                &table[self.0 as usize]
            }
        }
    };
}

define_table_index! {
    /// One of the constants of a program.
    ConstantIndex
}
define_table_index! {
    /// One of the functions of a program.
    FunctionIndex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_a_jump_lands_where_its_offset_was_computed_for() {
        let jump: InstructionAddress = InstructionAddress::at(3);
        for distance in [1, 2, 10] {
            let target: InstructionAddress = InstructionAddress::at(3 + distance);
            assert_eq!(jump.next().offset_by(jump.offset_to(target)), target);
        }
        assert_eq!(jump.offset_to(jump.next()), JumpOffset::UNKNOWN);
    }

    #[test]
    fn test_slots_follow_the_parameters() {
        let second: LocalSlot = LocalSlot::FIRST.next();
        assert_eq!(LocalSlot::after_parameters(Arity::NONE), LocalSlot::FIRST);
        assert_eq!(LocalSlot::after_parameters(Arity::TWO), second.next());
        assert_eq!(second.next().variables_before(Arity::ONE), 1);
        assert_eq!(second.slots_before_added_to(3), 4);
    }

    #[test]
    fn test_a_slot_is_found_above_the_base_of_its_frame() {
        let second: LocalSlot = LocalSlot::FIRST.next();
        let mut values: Vec<char> = vec!['a', 'b', 'c'];
        assert_eq!(second.select(&values, FrameBase::at(1)), &'c');
        *second.select_mut(&mut values, FrameBase::at(0)) = 'd';
        assert_eq!(values, ['a', 'd', 'c']);
    }

    #[test]
    fn test_removing_a_frame_keeps_what_is_below_it() {
        let mut values: Vec<char> = vec!['a', 'b', 'c'];
        FrameBase::at(1).remove_from(&mut values);
        assert_eq!(values, ['a']);
    }

    #[test]
    fn test_items_are_found_by_the_index_that_they_were_added_under() {
        let mut table: Vec<char> = Vec::new();
        let first: ConstantIndex = ConstantIndex::next_in(&table);
        table.push('a');
        let second: ConstantIndex = ConstantIndex::next_in(&table);
        table.push('b');
        assert_eq!((first.select(&table), second.select(&table)), (&'a', &'b'));
    }
}

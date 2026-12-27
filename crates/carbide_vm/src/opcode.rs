use crate::address::{ConstantIndex, JumpOffset, LocalSlot};
use crate::program::{EmittedBuiltin, EmittedCall};
use carbide_types::{Arity, PartIndex, VariantIndex};

/// One instruction. Every instruction is 64 bits, aligned to 64 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(align(8))]
pub enum OpCode {
    /// Pushes a copy of a constant of the program.
    PushConstant(ConstantIndex),
    /// Pushes a copy of a local variable of the current function.
    GetLocal(LocalSlot),
    /// Pops a value into a local variable.
    SetLocal(LocalSlot),
    /// Copies the value on top of the stack into a local variable, and leaves it on the stack.
    TeeLocal(LocalSlot),
    /// Calls a function of the program, whose arguments are on top of the stack, and replaces them by its result.
    CallFunction(EmittedCall),
    /// Replaces the arguments of a built-in function by its result.
    CallBuiltin(EmittedBuiltin),
    /// Pops a `Bool` and jumps if it is `false`.
    BranchIfFalse(JumpOffset),
    Jump(JumpOffset),
    /// Pops an enum value and jumps unless it is the given variant.
    JumpUnlessVariant {
        variant_index: VariantIndex,
        offset: JumpOffset,
    },
    /// Replaces that many values by a struct of them, in order.
    MakeStruct(Arity),
    /// Replaces `payload_count` values by a variant of an enum that holds them, in order.
    MakeEnum {
        variant_index: VariantIndex,
        payload_count: Arity,
    },
    /// Replaces a struct or enum value by one of its fields or payload values.
    GetField(PartIndex),
    /// Replaces the frame of the current function by its result.
    Return,
    /// Marks code that the checker proves unreachable: the failure of the last arm of an exhaustive `match`.
    Unreachable,
}

#[cfg(test)]
mod tests {
    use super::OpCode;
    use std::mem::{align_of, size_of};

    #[test]
    fn test_instructions_are_64_bits() {
        assert_eq!(size_of::<OpCode>(), 8);
        assert_eq!(align_of::<OpCode>(), 8);
    }
}

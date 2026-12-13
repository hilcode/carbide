use carbide_ast::Builtin;
use carbide_types::{PrimitiveType, VariantIndex};

/// One instruction. Every instruction fits in 64 bits.
///
/// Jumps only go forward: programs have no loops yet, and the offsets count the instructions that follow the jump.
/// Offsets and function indexes are relative to the function and the program respectively, so code needs no
/// relocation when functions are laid out one after the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpCode {
    /// Pushes a copy of a constant of the program.
    PushConstant(u32),
    /// Pushes a copy of a local variable of the current function. The parameters are its first locals.
    GetLocal(u32),
    /// Pops a value into a local variable.
    SetLocal(u32),
    /// Calls a function of the program, whose arguments are on top of the stack, and pushes its result.
    CallFunction(u32),
    /// Pops the arguments of a built-in function and pushes its result. `operand` is the type of the first argument.
    CallBuiltin {
        builtin: Builtin,
        operand: PrimitiveType,
    },
    /// Pops a `Bool` and skips the given number of instructions if it is `false`.
    BranchIfFalse(u32),
    Jump(u32),
    /// Pops an enum value and skips the given number of instructions unless it is the given variant.
    JumpUnlessVariant {
        variant_index: VariantIndex,
        offset: u32,
    },
    /// Pops that many values and pushes a struct of them, in order.
    MakeStruct(u16),
    /// Pops `payload_count` values and pushes an enum value of them, in order.
    MakeEnum {
        variant_index: VariantIndex,
        payload_count: u16,
    },
    /// Pops a struct or enum value and pushes one of its fields or payload values.
    GetField(u16),
    /// Pops the result of the current function and returns it to the caller.
    Return,
    /// Marks code that the checker proves unreachable, such as the failure of the last arm of an exhaustive `match`.
    Unreachable,
}

#[cfg(test)]
mod tests {
    use super::OpCode;
    use carbide_ast::Builtin;
    use carbide_types::PrimitiveType;
    use std::mem::size_of;

    #[test]
    fn test_instructions_are_64_bits() {
        assert!(size_of::<OpCode>() <= 8);
        let instruction: OpCode = OpCode::CallBuiltin {
            builtin: Builtin::Add,
            operand: PrimitiveType::F64,
        };
        assert_eq!(instruction, instruction);
    }
}

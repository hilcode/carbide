use carbide_ast::{BinaryOperator, CollectionOperation, UnaryOperator};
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
    /// Pops the arguments of a host function of the program and pushes its result. The number of arguments is that of
    /// the `HostFunctionEntry` with this index.
    CallHost(u32),
    /// Pops the operand of a unary operator and pushes its result. `operand` is the type of the operand.
    CallUnary {
        operator: UnaryOperator,
        operand: PrimitiveType,
    },
    /// Pops the two operands of a binary operator and pushes its result. `operand` is the type of the first operand.
    CallBinary {
        operator: BinaryOperator,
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
    /// Pops `argument_count` values and pushes the result of a built-in operation on collections.
    CallCollection {
        operation: CollectionOperation,
        argument_count: u32,
    },
    /// Pops a list and pushes the list of the results of calling a function of the program on each element.
    MapFunction(u32),
    /// Pops a collection and an initial value, and pushes the result of calling a function of the program with the
    /// accumulated value and each element, or each key and value of a map, in order.
    FoldFunction(u32),
    /// Like `MapFunction`, with a host function, given by its index among the host functions of the program.
    MapHost(u32),
    /// Like `FoldFunction`, with a host function.
    FoldHost(u32),
    /// Like `MapFunction`, with an operator such as `sqrt`. `operand` is the type of the elements.
    MapOperator {
        operator: UnaryOperator,
        operand: PrimitiveType,
    },
    /// Like `FoldFunction`, with an operator such as `+`. `operand` is the type of the initial value.
    FoldOperator {
        operator: BinaryOperator,
        operand: PrimitiveType,
    },
    /// Pops the result of the current function and returns it to the caller.
    Return,
    /// Marks code that the checker proves unreachable, such as the failure of the last arm of an exhaustive `match`.
    Unreachable,
}

#[cfg(test)]
mod tests {
    use super::OpCode;
    use carbide_ast::BinaryOperator;
    use carbide_types::PrimitiveType;
    use std::mem::size_of;

    #[test]
    fn test_instructions_are_64_bits() {
        assert!(size_of::<OpCode>() <= 8);
        let instruction: OpCode = OpCode::CallBinary {
            operator: BinaryOperator::Add,
            operand: PrimitiveType::F64,
        };
        assert_eq!(instruction, instruction);
    }
}

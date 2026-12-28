//! The Carbide virtual machine: bytecode, values, and the interpreter that runs them.
//!
//! A `Program` is linear bytecode together with the `StackLimit` that its compiler computes statically. `CarbideVm`
//! allocates its stacks to those limits before it runs a program, and they never grow while it does.
//!
//! Only a correct compiler's output is meaningful. A program that breaks an invariant of the VM, such as by taking a
//! value from an empty stack, is a bug in Carbide, so it panics instead of returning a `VmError`.

mod address;
mod builtin;
mod call_stack;
mod error;
mod opcode;
mod operation;
mod printer;
mod program;
mod stack;
mod value;
mod vm;

pub use address::{ConstantIndex, FunctionIndex, JumpOffset, LocalSlot};
pub use error::{ExecutionError, VmError};
pub use opcode::OpCode;
pub use operation::{
    ArithmeticOperation, BinaryOperation, BuiltinOperation, Comparison, FloatType, IntegerWidth, NumberType,
    UnaryOperation,
};
pub use printer::ValuePrinter;
pub use program::{
    CallRequirement, EmittedBuiltin, EmittedCall, EndedFunction, FrameLayout, JumpKind, OpenFunction, OpenJump,
    Program, ProgramBuilder, StackLimit,
};
pub use value::{SharedValueList, Value};
pub use vm::CarbideVm;

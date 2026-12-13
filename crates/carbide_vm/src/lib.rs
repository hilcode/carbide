//! The Carbide virtual machine: bytecode, values, and the interpreter that runs them.
//!
//! A `Program` is linear bytecode plus the sizes of the two stacks it needs, which its compiler computes statically.
//! `CarbideVm` allocates both stacks to those sizes before it runs and never grows them.
mod arithmetic;
mod collection;
mod error;
mod opcode;
mod ordered_value;
mod printer;
mod program;
mod value;
mod vm;

pub use error::VmError;
pub use opcode::OpCode;
pub use ordered_value::OrderedValue;
pub use printer::{PrintError, ValuePrinter};
pub use program::{FunctionEntry, Program};
pub use value::Value;
pub use vm::CarbideVm;

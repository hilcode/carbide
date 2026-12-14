//! The Carbide virtual machine: bytecode, values, and the interpreter that runs them.
//!
//! A `Program` is linear bytecode plus the sizes of the two stacks it needs, which its compiler computes statically.
//! `CarbideVm` allocates both stacks to those sizes before it runs and never grows them.
mod arithmetic;
mod collection;
mod error;
mod gas;
mod host;
mod host_type;
mod opcode;
mod ordered_value;
mod printer;
mod program;
mod value;
mod value_kind;
mod vm;

pub use error::VmError;
pub use gas::Gas;
pub use host::{BoundProgram, HostError, HostFunction, HostRegistry, HostRegistryError};
pub use host_type::HostType;
pub use opcode::OpCode;
pub use ordered_value::OrderedValue;
pub use printer::{PrintError, ValuePrinter};
pub use program::{FunctionEntry, HostFunctionEntry, HostSignature, Program};
pub use value::Value;
pub use value_kind::ValueKind;
pub use vm::CarbideVm;

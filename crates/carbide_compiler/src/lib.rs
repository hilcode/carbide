//! Compiles checked modules to bytecode.
//!
//! The compiler walks every function body once, so its running time is linear in the size of the program. Locals live
//! in numbered slots of the function's frame, `match` becomes a chain of tests, and new-types disappear because they
//! are stored as the value that they wrap. It also computes how large the stacks of the VM can get.
mod compiler;
mod emitter;
mod error;
mod function_compiler;
mod host_functions;
mod stack_bounds;
#[cfg(test)]
mod test_support;

pub use compiler::Compiler;
pub use error::CompileError;

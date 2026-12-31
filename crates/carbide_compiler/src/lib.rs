//! Compiles a checked `Module` to the bytecode of `carbide_vm`.
//!
//! Each function body is walked once, so compiling is linear in the size of the program, and a function compiles to
//! at most 4 instructions per node and per pattern node, plus its `Return`, except that a `map` or `fold` takes up to
//! 8. Parameters, `let` variables, and pattern variables live in numbered slots of the function's frame, a `match`
//! becomes a chain of tests, `and` and `or` become branches, `map` and `fold` become loops with direct calls, and
//! new-types disappear, because a value of one is stored as the value that it wraps.
//!
//! Nothing recurses once per level of nesting: the work that remains is kept on a stack.

mod collection_type;
mod compiler;
mod emitter;
mod error;
mod function_compiler;
mod local_scope;
mod loop_compiler;
mod match_compiler;

pub use compiler::Compiler;
pub use error::CompileError;

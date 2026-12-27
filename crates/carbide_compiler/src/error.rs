use carbide_types::{Arity, FunctionName};
use thiserror::Error;

/// Why a module cannot be compiled to a program.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CompileError {
    #[error("The program has no function `{0}` to run")]
    EntryFunctionNotFound(FunctionName),
    #[error("The function `{name}` cannot be run, because it takes parameters ({parameter_count})")]
    EntryFunctionHasParameters { name: FunctionName, parameter_count: Arity },
}

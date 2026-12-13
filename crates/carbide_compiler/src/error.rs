use carbide_ast::FunctionName;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CompileError {
    #[error("The program has no function '{0}' to run")]
    EntryFunctionNotFound(String),
    #[error("The function '{name}' to run takes {parameter_count} parameters, but must take none")]
    EntryFunctionHasParameters { name: FunctionName, parameter_count: usize },
}

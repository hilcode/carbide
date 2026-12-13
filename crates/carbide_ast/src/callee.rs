use crate::builtin::Builtin;
use crate::name::FunctionName;

/// What a call node calls.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Callee {
    /// A function that the module defines.
    Function(FunctionName),
    Builtin(Builtin),
}

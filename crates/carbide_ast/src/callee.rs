use crate::builtin::{CollectionOperation, Operator};
use crate::name::FunctionName;

/// What a call node calls.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Callee {
    /// A function that the module defines.
    Function(FunctionName),
    /// A host function that the module declares and the embedding host implements.
    Host(FunctionName),
    Operator(Operator),
    Collection(CollectionOperation),
}

/// The function that `map` or `fold` calls. It is named in the source, not computed, so there is no function value.
/// `O` is the kind of operator that the function may be: `map` takes unary ones and `fold` binary ones.
#[derive(Debug, Clone, PartialEq)]
pub enum FunctionReference<O> {
    /// A function that the module defines.
    Defined(FunctionName),
    /// A host function that the module declares.
    Host(FunctionName),
    Operator(O),
}

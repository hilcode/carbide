use thiserror::Error;

/// A way in which a correct program can fail while it runs.
///
/// Violated VM invariants, such as stack underflow or a value of the wrong type, are bugs in Carbide rather than
/// program errors, so they panic instead of appearing here.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum VmError {
    #[error("Division by zero")]
    DivideByZero,
    #[error("Square root of a negative number")]
    NegativeSquareRoot,
    #[error("Integer overflow")]
    IntegerOverflow,
}

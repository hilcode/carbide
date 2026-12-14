use crate::host_type::HostType;
use crate::value_kind::ValueKind;
use smol_str::SmolStr;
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
    #[error("The gas limit was reached")]
    GasExhausted,
    #[error("Host function `{0}` is not registered")]
    UnboundHostFunction(SmolStr),
    #[error("Host function `{0}` is registered with another signature than the program declares")]
    HostSignatureMismatch(SmolStr),
    #[error("Host function `{function}` returned a {found} value that is not a value of type {expected}")]
    HostResultMismatch {
        function: SmolStr,
        expected: HostType,
        found: ValueKind,
    },
    #[error("Host function `{function}` failed: {message}")]
    HostFailure { function: SmolStr, message: SmolStr },
    #[error("Host function `{function}` panicked: {message}")]
    HostPanic { function: SmolStr, message: SmolStr },
}

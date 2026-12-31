use crate::value::ValueLimit;
use carbide_types::NodeLocation;
use thiserror::Error;

/// A way in which a correct program can fail while it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum VmError {
    #[error("Division by zero")]
    DivideByZero,
    #[error("Square root of a negative number")]
    NegativeSquareRoot,
    #[error("Integer overflow")]
    IntegerOverflow,
    #[error("A value would hold more than {0} values")]
    ValueTooLarge(ValueLimit),
}

/// A `VmError`, and the node whose evaluation caused it.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{kind} in function `{function}`", function = .location.function())]
pub struct ExecutionError {
    kind: VmError,
    location: NodeLocation,
}

impl ExecutionError {
    pub(crate) const fn new(kind: VmError, location: NodeLocation) -> Self {
        Self { kind, location }
    }

    #[must_use]
    pub const fn kind(&self) -> VmError {
        self.kind
    }

    /// The node that failed, which a `SourceMap` can find in the source text.
    #[must_use]
    pub const fn location(&self) -> &NodeLocation {
        &self.location
    }
}

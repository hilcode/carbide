use carbide_ast::{AstError, VariableName};
use carbide_types::TypeId;
use carbide_vm::Gas;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum GpError {
    #[error(transparent)]
    Ast(#[from] AstError),

    #[error("`{0}` is allowed as a terminal but is not a parameter of the candidate")]
    UnknownTerminal(VariableName),

    #[error("The allowed operators and terminals cannot build an expression of type {0:?}")]
    CannotGenerate(TypeId),

    #[error("The parents have no two subtrees of one type that can replace each other")]
    NoCompatibleSubtrees,

    #[error(
        "No subtree of the candidate can be replaced by an expression that the allowed operators and terminals build"
    )]
    NoReplaceableSubtree,

    #[error("The range of ephemeral constants is empty or not finite")]
    InvalidConstantRange,

    #[error("The probability {0} is not between 0 and 1")]
    InvalidProbability(f64),

    #[error("The deviation {0} is not a finite number that is zero or more")]
    InvalidDeviation(f64),

    #[error("A replacement subtree must be at least one node high")]
    InvalidReplacementHeight,

    #[error("The parsimony coefficient {0} is not a finite number that is zero or more")]
    InvalidParsimonyCoefficient(f64),

    #[error("The gas bounds are inconsistent: need {minimum:?} <= {initial:?} <= {maximum:?}")]
    InvalidGasBounds { minimum: Gas, initial: Gas, maximum: Gas },
}

//! The typed syntax tree. An `AstBuffer` holds one tree of nodes, each of which carries the `TypeId` of its value,
//! and only an `AstBuilder` makes one from scratch.

mod buffer;
mod callee;
mod deferred;
mod error;
mod function;
mod kind;
mod name;
mod node;
mod node_ref;
mod pattern;

pub use buffer::{AstBuffer, AstBuilder};
pub use callee::Callee;
pub use carbide_tree::{NodeLimit, TreeError};
pub use error::AstError;
pub use function::{
    FunctionDefinition, FunctionSignature, FunctionSignatureBuilder, ParameterDefinition, VacantParameter,
};
pub use kind::NodeKind;
pub use name::VariableName;
pub use node::NodeSpec;
pub use node_ref::NodeRef;
pub use pattern::{
    ConstructorKind, MatchPattern, MatchPatternBuilder, MatchPatternKind, MatchPatternRef, MatchPatternSpec,
};

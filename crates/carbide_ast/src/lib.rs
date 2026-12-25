//! The typed syntax tree. An `AstBuffer` holds one tree of nodes, each of which carries the `TypeId` of its value,
//! and only an `AstBuilder` makes one from scratch.

mod buffer;
mod callee;
mod error;
mod kind;
mod literal;
mod name;
mod node;
mod node_ref;

pub use buffer::{AstBuffer, AstBuilder};
pub use callee::{Builtin, Callee};
pub use carbide_tree::{ChildCount, NodeLimit, NodePosition, TreeError};
pub use error::AstError;
pub use kind::NodeKind;
pub use literal::LiteralValue;
pub use name::{FunctionName, VariableName};
pub use node::NodeSpec;
pub use node_ref::NodeRef;

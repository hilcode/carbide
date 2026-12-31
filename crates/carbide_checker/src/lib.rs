//! Resolves names and checks types, turning a syntax tree into a typed `Module`.
//!
//! The definitions are checked one at a time, in source order: a type is registered, and a function has its
//! signature collected and its body checked into a typed `AstBuffer`. A definition can only use the ones before it,
//! so no type contains itself and no function calls itself. Checking stops at the first error, as parsing does.
//!
//! As in the parser, nothing recurses once per level of nesting: every traversal keeps its own stack of pending
//! work.

mod body;
mod builtin_signature;
mod checker;
mod collection_signature;
mod constructor;
mod coverage;
mod error;
mod lookup;
mod module;
mod pattern;
mod signature;
mod type_registrar;

pub use checker::Checker;
pub use error::{ArgumentRecipient, CheckError, CheckErrorKind};
pub use module::Module;

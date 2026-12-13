//! Resolves names and checks types, turning a syntax tree into a typed `Module`.
//!
//! Checking happens in stages: type definitions are registered, function signatures are collected, each function
//! body is checked into a typed `AstBuffer`, and finally the call graph is checked for cycles. Checking stops at the
//! first error, like parsing does.
mod builtin;
mod call_graph;
mod checker;
mod collection_builtin;
mod constructor;
pub mod error;
mod exhaustiveness;
mod expression;
mod function_table;
mod pattern;
#[cfg(test)]
mod test_support;
mod type_declarations;
mod type_lookup;

pub use checker::Checker;
pub use error::{CheckError, CheckErrorKind};

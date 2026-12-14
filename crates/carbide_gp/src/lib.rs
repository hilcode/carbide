//! Genetic programming on Carbide trees: type-safe generation, crossover, and mutation of candidate expressions,
//! and the pressures (parsimony and gas) that keep candidates small and cheap.
//!
//! Every operation matches subtrees by `TypeId` and checks that the variables of a moved subtree are visible at its
//! new place, so whatever it makes type checks and compiles, with no repair step. Randomness comes from a seeded
//! `RandomSource`, so a run can be repeated.
mod constants;
mod crossover;
mod error;
#[cfg(test)]
mod evolution_tests;
mod gas;
mod generator;
mod grammar;
mod mutation;
mod parsimony;
mod random_source;
mod scope;
#[cfg(test)]
mod test_support;
mod tree;
mod vocabulary;

pub use constants::ConstantRanges;
pub use crossover::Crossover;
pub use error::GpError;
pub use gas::AdaptiveGas;
pub use generator::{Generator, GrowthMethod};
pub use mutation::{MutationConfig, Mutator};
pub use parsimony::Parsimony;
pub use random_source::RandomSource;
pub use scope::{Binding, Scope};
pub use vocabulary::Vocabulary;

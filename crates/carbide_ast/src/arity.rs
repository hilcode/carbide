use carbide_tree::ChildCount;
use std::fmt::{Display, Formatter, Result as FmtResult};

/// How many arguments a function or constructor takes or is given, or how many sub-patterns a constructor has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Arity(ChildCount);

impl Arity {
    pub const NONE: Self = Self(ChildCount::NONE);
    pub const ONE: Self = Self(ChildCount::ONE);
    pub const TWO: Self = Self(ChildCount::TWO);

    /// The arity of something that is known to have fewer than 2^32 parts.
    ///
    /// # Panics
    ///
    /// If `count` is 2^32 or more.
    #[must_use]
    pub fn of(count: usize) -> Self {
        Self(ChildCount::of(count))
    }

    /// The child count of a node that has one child for each.
    #[must_use]
    pub const fn child_count(self) -> ChildCount {
        self.0
    }
}

impl Display for Arity {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        self.0.fmt(formatter)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_arity_is_shown_and_counted_as_a_number() {
        for (arity, count) in [(Arity::NONE, 0), (Arity::ONE, 1), (Arity::TWO, 2), (Arity::of(3), 3)] {
            assert_eq!(arity.to_string(), count.to_string());
            assert_eq!(arity.child_count(), ChildCount::new(count));
        }
    }

    #[test]
    #[should_panic(expected = "there are fewer than 2^32 parts")]
    fn test_arity_of_too_many_parts() {
        let _ = Arity::of(usize::MAX);
    }
}

use carbide_tree::ChildCount;
use std::fmt::{Display, Formatter, Result as FmtResult};

/// How many arguments a function or constructor takes or is given, or how many sub-patterns a constructor has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Arity(ChildCount);

impl Arity {
    pub const NONE: Self = Self(ChildCount::NONE);
    pub const ONE: Self = Self(ChildCount::ONE);
    pub const TWO: Self = Self(ChildCount::TWO);
    pub const THREE: Self = Self(ChildCount::new(3));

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

    /// How many things there are once one is added to `count` for each of these.
    #[must_use]
    pub const fn added_to(self, count: u32) -> u32 {
        self.0.added_to(count)
    }

    /// How many of `count` things are left once one is taken for each of these.
    ///
    /// # Panics
    ///
    /// If there are fewer than that.
    #[must_use]
    pub const fn taken_from(self, count: usize) -> usize {
        self.0.taken_from(count)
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
    fn test_one_thing_is_added_for_each() {
        for (arity, total) in [(Arity::NONE, 2), (Arity::ONE, 3), (Arity::of(3), 5)] {
            assert_eq!(arity.added_to(2), total);
        }
    }

    #[test]
    fn test_one_thing_is_taken_for_each() {
        for (arity, left) in [(Arity::NONE, 3), (Arity::ONE, 2), (Arity::of(3), 0)] {
            assert_eq!(arity.taken_from(3), left);
        }
    }

    #[test]
    #[should_panic(expected = "there are enough to take from")]
    fn test_more_cannot_be_taken_than_there_is() {
        let _ = Arity::TWO.taken_from(1);
    }

    #[test]
    #[should_panic(expected = "there are fewer than 2^32 parts")]
    fn test_arity_of_too_many_parts() {
        let _ = Arity::of(usize::MAX);
    }
}

use std::fmt::{Display, Formatter, Result as FmtResult};

/// How many levels a tree has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Depth(u32);

impl Depth {
    /// The depth of no tree at all: the depth below a leaf.
    pub(crate) const EMPTY: Self = Self(0);
    /// The most levels that a tree can have. It bounds the recursion of everything that walks a tree, so a
    /// tree that a program (or a genetic operator) builds cannot overflow the stack of a walker.
    pub const MAXIMUM: Self = Self(256);

    /// The depth of a tree with this many levels.
    #[must_use]
    pub const fn of(levels: u32) -> Self {
        Self(levels)
    }

    /// The depth of a node whose deepest child has this depth, or `None` if that would exceed `MAXIMUM`.
    #[must_use]
    pub(crate) const fn with_parent(self) -> Option<Self> {
        if self.0 < Self::MAXIMUM.0 {
            Some(Self(self.0 + 1))
        } else {
            None
        }
    }
}

impl Display for Depth {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        write!(formatter, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::Depth;

    #[test]
    fn test_display_is_the_number_of_levels() {
        assert_eq!(Depth::MAXIMUM.to_string(), "256");
        assert_eq!(Depth::EMPTY.to_string(), "0");
        assert_eq!(Depth::of(3).to_string(), "3");
    }

    #[test]
    fn test_with_parent_stops_at_maximum() {
        let mut depth: Depth = Depth::EMPTY;
        let mut levels: u32 = 0;
        while let Some(deeper) = depth.with_parent() {
            depth = deeper;
            levels += 1;
        }
        assert_eq!(levels, 256);
        assert_eq!(depth, Depth::MAXIMUM);
        assert!(Depth::EMPTY < Depth::MAXIMUM);
    }
}

/// How many children a node has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChildCount(u32);

impl ChildCount {
    pub const NONE: Self = Self(0);
    pub const ONE: Self = Self(1);
    pub const TWO: Self = Self(2);
    pub const THREE: Self = Self(3);

    #[must_use]
    pub const fn new(count: u32) -> Self {
        Self(count)
    }

    /// The count of the children in a collection of `len`.
    #[must_use]
    pub fn of_len(len: usize) -> Self {
        Self(u32::try_from(len).expect("a node has fewer than 2^32 children"))
    }

    /// The count with one child fewer, or `None` if there are no children. Loops that visit the children
    /// of a node repeat this until it runs out.
    #[must_use]
    pub(crate) const fn without_one_child(self) -> Option<Self> {
        match self.0.checked_sub(1) {
            Some(fewer) => Some(Self(fewer)),
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ChildCount;

    #[test]
    fn test_without_one_child_counts_down_to_none() {
        assert_eq!(ChildCount::NONE.without_one_child(), None);
        assert_eq!(ChildCount::ONE.without_one_child(), Some(ChildCount::NONE));
        assert_eq!(ChildCount::new(3).without_one_child(), Some(ChildCount::TWO));
    }
}

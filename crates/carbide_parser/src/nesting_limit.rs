use std::fmt::Display;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;

/// How deeply source text may nest: the most lists that can be open at once, and the most fields
/// that a field access can chain. Everything that walks or drops the syntax tree recurses once
/// per level, so unbounded nesting would overflow the stack, which aborts the process instead of
/// returning an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NestingLimit(u32);

impl NestingLimit {
    /// Needs well under a megabyte of stack to parse.
    pub const DEFAULT: Self = Self(256);

    #[must_use]
    pub const fn new(levels: u32) -> Self {
        Self(levels)
    }

    /// Whether source text may nest this many levels.
    pub(crate) const fn allows(self, levels: usize) -> bool {
        levels <= self.0 as usize
    }

    #[cfg(test)]
    #[must_use]
    pub fn levels(self) -> usize {
        usize::try_from(self.0).unwrap()
    }
}

impl Default for NestingLimit {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Display for NestingLimit {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        self.0.fmt(formatter)
    }
}

#[cfg(test)]
mod tests {
    use super::NestingLimit;

    #[test]
    fn test_limit_allows_up_to_its_levels() {
        let limit: NestingLimit = NestingLimit::new(3);
        assert!(limit.allows(0));
        assert!(limit.allows(3));
        assert!(!limit.allows(4));
        assert!(!limit.allows(usize::MAX));
        assert_eq!(limit.to_string(), "3");
        assert_eq!(NestingLimit::default(), NestingLimit::DEFAULT);
        assert_eq!(NestingLimit::DEFAULT.levels(), 256);
    }
}

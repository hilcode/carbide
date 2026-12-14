/// The number of nodes that a rewrite may build. Nodes are numbered from zero, so a limit of `n` allows the nodes
/// `0` up to but not including `n`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeLimit(u32);

impl NodeLimit {
    /// No limit other than the number of nodes that a `NodeTable` can number.
    pub const UNLIMITED: Self = Self(u32::MAX);

    #[must_use]
    pub const fn new(node_count: u32) -> Self {
        Self(node_count)
    }

    /// Whether a table of `node_count` nodes has room for one more.
    #[must_use]
    pub const fn allows_another_after(self, node_count: u32) -> bool {
        node_count < self.0
    }
}

impl Default for NodeLimit {
    fn default() -> Self {
        Self::UNLIMITED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_no_limit_is_the_default() {
        assert_eq!(NodeLimit::default(), NodeLimit::UNLIMITED);
        assert_ne!(NodeLimit::new(0), NodeLimit::UNLIMITED);
        assert!(NodeLimit::default().allows_another_after(u32::MAX - 1));
    }

    #[test]
    fn test_a_limit_allows_the_nodes_below_it() {
        let limit: NodeLimit = NodeLimit::new(2);
        assert!(limit.allows_another_after(1));
        assert!(!limit.allows_another_after(2));
        assert!(!NodeLimit::new(0).allows_another_after(0));
    }
}

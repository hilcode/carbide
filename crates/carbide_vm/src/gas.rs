/// An amount of gas: the number of steps that a run may take. The VM spends one unit per instruction, and one more
/// for every element that `map` and `fold` go through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Gas(u64);

impl Gas {
    /// A limit that no run reaches.
    pub const UNLIMITED: Self = Self(u64::MAX);

    #[must_use]
    pub const fn new(steps: u64) -> Self {
        Self(steps)
    }

    #[must_use]
    pub const fn steps(self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::Gas;

    #[test]
    fn test_gas_holds_its_steps_and_orders_by_them() {
        assert_eq!(Gas::new(7).steps(), 7);
        assert!(Gas::new(0) < Gas::new(1));
        assert!(Gas::new(u64::MAX - 1) < Gas::UNLIMITED);
    }
}

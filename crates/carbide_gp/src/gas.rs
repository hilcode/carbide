use crate::error::GpError;
use carbide_vm::Gas;

/// The gas limit of each generation, set from how much gas the successful candidates of the generation before it
/// used: `clamp(2.0 * median, minimum, maximum)`.
///
/// The median ignores the candidates that ran into the limit, however many there are. The `HEADROOM` lets offspring
/// that do somewhat more than their parents still finish, and the bounds keep the limit from collapsing when the
/// candidates are trivial or from growing without end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdaptiveGas {
    minimum: Gas,
    initial: Gas,
    maximum: Gas,
}

impl Default for AdaptiveGas {
    fn default() -> Self {
        Self {
            minimum: Gas::new(500),
            initial: Gas::new(1_000),
            maximum: Gas::new(100_000),
        }
    }
}

impl AdaptiveGas {
    /// How many times the median gas the next limit is.
    pub const HEADROOM: f64 = 2.0;

    /// Fails unless `minimum <= initial <= maximum`.
    pub fn new(minimum: Gas, initial: Gas, maximum: Gas) -> Result<Self, GpError> {
        if minimum <= initial && initial <= maximum {
            Ok(Self {
                minimum,
                initial,
                maximum,
            })
        } else {
            Err(GpError::InvalidGasBounds {
                minimum,
                initial,
                maximum,
            })
        }
    }

    /// The limit of the first generation.
    #[must_use]
    pub fn initial_limit(self) -> Gas {
        self.initial
    }

    /// The limit of the next generation, given the gas that each successful candidate of this one used. If no
    /// candidate succeeded there is nothing to learn from, so the limit stays what it was.
    #[must_use]
    pub fn next_limit(self, current: Gas, used_by_successful: &[Gas]) -> Gas {
        let Some(median) = Self::median(used_by_successful) else {
            return current;
        };
        // Converting a float to an integer saturates, so even a huge median ends up at the maximum.
        let scaled: u64 = (Self::HEADROOM * median).ceil() as u64;
        Gas::new(scaled).clamp(self.minimum, self.maximum)
    }

    /// The median of the amounts, which is the mean of the two in the middle when there are an even number of them.
    fn median(amounts: &[Gas]) -> Option<f64> {
        let mut sorted: Vec<u64> = amounts.iter().map(|amount: &Gas| amount.steps()).collect();
        sorted.sort_unstable();
        let middle: usize = sorted.len() / 2;
        match sorted.len() {
            0 => None,
            length if length % 2 == 1 => Some(sorted[middle] as f64),
            _ => Some((sorted[middle - 1] as f64 + sorted[middle] as f64) / 2.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AdaptiveGas;
    use crate::error::GpError;
    use carbide_vm::Gas;

    fn gases(amounts: &[u64]) -> Vec<Gas> {
        amounts.iter().map(|amount: &u64| Gas::new(*amount)).collect()
    }

    #[test]
    fn test_the_defaults_are_the_documented_bounds() {
        let adaptive: AdaptiveGas = AdaptiveGas::default();
        assert_eq!(adaptive.initial_limit(), Gas::new(1_000));
        assert_eq!(adaptive.next_limit(Gas::new(1_000), &gases(&[1])), Gas::new(500));
        assert_eq!(
            adaptive.next_limit(Gas::new(1_000), &gases(&[10_000_000])),
            Gas::new(100_000)
        );
    }

    #[test]
    fn test_the_next_limit_is_twice_the_median_for_one_odd_and_even_numbers_of_candidates() {
        let adaptive: AdaptiveGas = AdaptiveGas::new(Gas::new(0), Gas::new(10), Gas::new(10_000)).unwrap();
        assert_eq!(adaptive.next_limit(Gas::new(10), &gases(&[300])), Gas::new(600));
        assert_eq!(
            adaptive.next_limit(Gas::new(10), &gases(&[500, 100, 300])),
            Gas::new(600)
        );
        assert_eq!(
            adaptive.next_limit(Gas::new(10), &gases(&[100, 200, 300, 400])),
            Gas::new(500)
        );
        assert_eq!(adaptive.next_limit(Gas::new(10), &gases(&[1, 2])), Gas::new(3));
    }

    #[test]
    fn test_the_median_ignores_extremely_expensive_candidates() {
        let adaptive: AdaptiveGas = AdaptiveGas::new(Gas::new(0), Gas::new(10), Gas::new(u64::MAX)).unwrap();
        let limit: Gas = adaptive.next_limit(Gas::new(10), &gases(&[100, 100, 100, 100, 1_000_000_000]));
        assert_eq!(limit, Gas::new(200));
    }

    #[test]
    fn test_without_successful_candidates_the_limit_stays() {
        let adaptive: AdaptiveGas = AdaptiveGas::default();
        assert_eq!(adaptive.next_limit(Gas::new(4_321), &[]), Gas::new(4_321));
    }

    #[test]
    fn test_the_limit_settles_when_the_candidates_stop_needing_more_gas() {
        let adaptive: AdaptiveGas = AdaptiveGas::default();
        let mut limit: Gas = adaptive.initial_limit();
        // Candidates that always use 300 steps: the limit moves to 600 at once and stays there.
        for _ in 0..5 {
            limit = adaptive.next_limit(limit, &gases(&[300, 300, 300]));
            assert_eq!(limit, Gas::new(600));
        }
        // Candidates that grow by half each generation: the limit follows and then stops at the maximum.
        let mut used: u64 = 300;
        for _ in 0..40 {
            used = used * 3 / 2;
            limit = adaptive.next_limit(limit, &gases(&[used]));
            assert!(Gas::new(500) <= limit && limit <= Gas::new(100_000));
        }
        assert_eq!(limit, Gas::new(100_000));
    }

    #[test]
    fn test_bounds_must_be_ordered() {
        assert!(AdaptiveGas::new(Gas::new(1), Gas::new(1), Gas::new(1)).is_ok());
        for (minimum, initial, maximum) in [(5, 1, 10), (1, 11, 10), (3, 2, 1)] {
            let error: GpError = AdaptiveGas::new(Gas::new(minimum), Gas::new(initial), Gas::new(maximum)).unwrap_err();
            assert!(matches!(error, GpError::InvalidGasBounds { .. }));
        }
    }
}

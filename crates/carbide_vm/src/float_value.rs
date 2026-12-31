//! Floats as a program sees them.

use std::cmp::Ordering;

/// A float on the operand stack. There is only one zero: `-0.0` becomes `0.0`, so no operation tells them apart.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub struct FloatValue(f64);

impl FloatValue {
    #[must_use]
    pub const fn new(number: f64) -> Self {
        Self(if number == 0.0 { 0.0 } else { number })
    }

    pub(crate) const fn get(self) -> f64 {
        self.0
    }

    /// The order of the keys of maps and sets: IEEE 754 `totalOrder`, except that every `NaN` is the same key, which
    /// comes after every other float.
    pub(crate) fn key_order(self, other: Self) -> Ordering {
        if self.0.is_nan() || other.0.is_nan() {
            self.0.is_nan().cmp(&other.0.is_nan())
        } else {
            self.0.total_cmp(&other.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::FloatValue;

    #[test]
    fn test_a_negative_zero_becomes_zero() {
        for zero in [0.0, -0.0] {
            assert!(FloatValue::new(zero).get().is_sign_positive());
        }
    }

    #[test]
    fn test_other_floats_keep_their_value() {
        for number in [-1.5, 2.5, f64::NEG_INFINITY, f64::MIN_POSITIVE] {
            assert_eq!(FloatValue::new(number).get().to_bits(), number.to_bits());
        }
        assert!(FloatValue::new(f64::NAN).get().is_nan());
    }
}

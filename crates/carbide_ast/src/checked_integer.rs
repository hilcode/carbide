/// An integer type whose arithmetic reports overflow and division by zero instead of failing. The VM and the constant
/// folding of the simplifier both use it, so that a folded expression gives the result that running it would.
pub trait CheckedInteger: Copy + PartialOrd + Default {
    fn checked_add(self, other: Self) -> Option<Self>;
    fn checked_sub(self, other: Self) -> Option<Self>;
    fn checked_mul(self, other: Self) -> Option<Self>;
    /// `None` for division by zero and for `MIN / -1`, whose result does not fit.
    fn checked_div(self, other: Self) -> Option<Self>;
    /// `None` for division by zero. `MIN % -1` is `0`, its mathematical value, although `checked_rem` of the standard
    /// library calls it an overflow.
    fn remainder(self, other: Self) -> Option<Self>;
}

macro_rules! implement_checked_integer {
    ($($integer:ty),*) => {$(
        impl CheckedInteger for $integer {
            fn checked_add(self, other: Self) -> Option<Self> { <$integer>::checked_add(self, other) }
            fn checked_sub(self, other: Self) -> Option<Self> { <$integer>::checked_sub(self, other) }
            fn checked_mul(self, other: Self) -> Option<Self> { <$integer>::checked_mul(self, other) }
            fn checked_div(self, other: Self) -> Option<Self> { <$integer>::checked_div(self, other) }
            fn remainder(self, other: Self) -> Option<Self> {
                (other != 0).then(|| <$integer>::wrapping_rem(self, other))
            }
        }
    )*};
}

implement_checked_integer!(i8, i16, i32, i64, i128, u8, u16, u32, u64, u128);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_arithmetic_reports_overflow() {
        assert_eq!(CheckedInteger::checked_add(1_i8, 2), Some(3));
        assert_eq!(CheckedInteger::checked_add(i8::MAX, 1), None);
        assert_eq!(CheckedInteger::checked_sub(0_u8, 1), None);
        assert_eq!(CheckedInteger::checked_mul(i32::MAX, 2), None);
    }

    #[test]
    fn test_division_by_zero_and_minimum_by_minus_one_fail() {
        assert_eq!(CheckedInteger::checked_div(7_i32, 2), Some(3));
        assert_eq!(CheckedInteger::checked_div(1_i32, 0), None);
        assert_eq!(CheckedInteger::checked_div(i32::MIN, -1), None);
    }

    #[test]
    fn test_remainder() {
        assert_eq!(CheckedInteger::remainder(-7_i64, 2), Some(-1));
        assert_eq!(CheckedInteger::remainder(7_u128, 4), Some(3));
        assert_eq!(CheckedInteger::remainder(1_u16, 0), None);
    }

    #[test]
    fn test_remainder_of_the_minimum_by_minus_one_is_zero() {
        assert_eq!(CheckedInteger::remainder(i8::MIN, -1), Some(0));
        assert_eq!(CheckedInteger::remainder(i32::MIN, -1), Some(0));
        assert_eq!(CheckedInteger::remainder(i128::MIN, -1), Some(0));
    }
}

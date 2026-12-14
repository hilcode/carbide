use crate::builtin::{BinaryOperator, UnaryOperator};
use crate::checked_integer::CheckedInteger;
use crate::literal::LiteralValue;
use std::ops::{Add, Div, Mul, Rem, Sub};

/// A float type whose arithmetic can produce an infinity or `NaN`.
trait FiniteFloat:
    Copy
    + PartialOrd
    + Add<Output = Self>
    + Sub<Output = Self>
    + Mul<Output = Self>
    + Div<Output = Self>
    + Rem<Output = Self>
{
    fn is_finite(self) -> bool;
}

macro_rules! implement_finite_float {
    ($($float:ty),*) => {$(
        impl FiniteFloat for $float {
            fn is_finite(self) -> bool { <$float>::is_finite(self) }
        }
    )*};
}

implement_finite_float!(f32, f64);

/// Matches two integer literals of the same type and folds them, for each of the given `LiteralValue` variants.
macro_rules! fold_integer_literals {
    ($operator:expr, $left:expr, $right:expr; $($variant:ident),*) => {
        match ($left, $right) {
            $((LiteralValue::$variant(left), LiteralValue::$variant(right)) => {
                Self::fold_integer($operator, *left, *right, LiteralValue::$variant)
            })*
            _ => None,
        }
    };
}

/// Evaluates operators on literals at simplification time, with the results that running them would give. A call that
/// would fail at run time (overflow, division by zero, a negative square root) is left alone, so the run still
/// reports the failure. So is a call whose float result is not finite, because a literal cannot spell an infinity or
/// `NaN`.
pub(crate) struct ConstantFolding;

impl ConstantFolding {
    pub(crate) fn unary(operator: UnaryOperator, operand: &LiteralValue) -> Option<LiteralValue> {
        match (operator, operand) {
            (UnaryOperator::Not, LiteralValue::Bool(truth)) => Some(LiteralValue::Bool(!truth)),
            (UnaryOperator::SquareRoot, LiteralValue::F32(number)) if *number >= 0.0 => {
                Self::finite_float(number.sqrt(), LiteralValue::F32)
            }
            (UnaryOperator::SquareRoot, LiteralValue::F64(number)) if *number >= 0.0 => {
                Self::finite_float(number.sqrt(), LiteralValue::F64)
            }
            _ => None,
        }
    }

    pub(crate) fn binary(operator: BinaryOperator, left: &LiteralValue, right: &LiteralValue) -> Option<LiteralValue> {
        match (left, right) {
            (LiteralValue::F32(left), LiteralValue::F32(right)) => {
                Self::fold_float(operator, *left, *right, LiteralValue::F32)
            }
            (LiteralValue::F64(left), LiteralValue::F64(right)) => {
                Self::fold_float(operator, *left, *right, LiteralValue::F64)
            }
            (LiteralValue::Bool(left), LiteralValue::Bool(right)) => Self::fold_boolean(operator, *left, *right),
            (LiteralValue::Char(left), LiteralValue::Char(right)) => {
                Self::fold_comparison(operator, left, right).map(LiteralValue::Bool)
            }
            (LiteralValue::String(left), LiteralValue::String(right)) => {
                Self::fold_comparison(operator, left, right).map(LiteralValue::Bool)
            }
            _ => Self::fold_integer_literals(operator, left, right),
        }
    }

    fn fold_integer_literals(
        operator: BinaryOperator,
        left: &LiteralValue,
        right: &LiteralValue,
    ) -> Option<LiteralValue> {
        fold_integer_literals!(operator, left, right; I8, I16, I32, I64, I128, U8, U16, U32, U64, U128)
    }

    fn fold_integer<Integer: CheckedInteger>(
        operator: BinaryOperator,
        left: Integer,
        right: Integer,
        wrap: fn(Integer) -> LiteralValue,
    ) -> Option<LiteralValue> {
        match operator {
            BinaryOperator::Add => left.checked_add(right).map(wrap),
            BinaryOperator::Subtract => left.checked_sub(right).map(wrap),
            BinaryOperator::Multiply => left.checked_mul(right).map(wrap),
            BinaryOperator::Divide => left.checked_div(right).map(wrap),
            BinaryOperator::Remainder => left.remainder(right).map(wrap),
            _ => Self::fold_comparison(operator, &left, &right).map(LiteralValue::Bool),
        }
    }

    fn fold_float<Float: FiniteFloat>(
        operator: BinaryOperator,
        left: Float,
        right: Float,
        wrap: fn(Float) -> LiteralValue,
    ) -> Option<LiteralValue> {
        match operator {
            BinaryOperator::Add => Self::finite_float(left + right, wrap),
            BinaryOperator::Subtract => Self::finite_float(left - right, wrap),
            BinaryOperator::Multiply => Self::finite_float(left * right, wrap),
            BinaryOperator::Divide => Self::finite_float(left / right, wrap),
            BinaryOperator::Remainder => Self::finite_float(left % right, wrap),
            _ => Self::fold_comparison(operator, &left, &right).map(LiteralValue::Bool),
        }
    }

    fn fold_boolean(operator: BinaryOperator, left: bool, right: bool) -> Option<LiteralValue> {
        let truth: bool = match operator {
            BinaryOperator::And => left & right,
            BinaryOperator::Or => left | right,
            BinaryOperator::Xor => left ^ right,
            BinaryOperator::Equal => left == right,
            BinaryOperator::NotEqual => left != right,
            _ => return None,
        };
        Some(LiteralValue::Bool(truth))
    }

    fn fold_comparison<Operand: PartialOrd + ?Sized>(
        operator: BinaryOperator,
        left: &Operand,
        right: &Operand,
    ) -> Option<bool> {
        match operator {
            BinaryOperator::LessThan => Some(left < right),
            BinaryOperator::LessThanOrEqual => Some(left <= right),
            BinaryOperator::GreaterThan => Some(left > right),
            BinaryOperator::GreaterThanOrEqual => Some(left >= right),
            BinaryOperator::Equal => Some(left == right),
            BinaryOperator::NotEqual => Some(left != right),
            _ => None,
        }
    }

    fn finite_float<Float: FiniteFloat>(number: Float, wrap: fn(Float) -> LiteralValue) -> Option<LiteralValue> {
        number.is_finite().then(|| wrap(number))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fold(operator: BinaryOperator, left: LiteralValue, right: LiteralValue) -> Option<LiteralValue> {
        ConstantFolding::binary(operator, &left, &right)
    }

    #[test]
    fn test_integer_arithmetic() {
        assert_eq!(
            fold(BinaryOperator::Add, LiteralValue::I32(2), LiteralValue::I32(3)),
            Some(LiteralValue::I32(5))
        );
        assert_eq!(
            fold(BinaryOperator::Subtract, LiteralValue::U8(2), LiteralValue::U8(3)),
            None
        );
        assert_eq!(
            fold(BinaryOperator::Multiply, LiteralValue::I8(-4), LiteralValue::I8(3)),
            Some(LiteralValue::I8(-12))
        );
        assert_eq!(
            fold(BinaryOperator::Divide, LiteralValue::I64(-7), LiteralValue::I64(2)),
            Some(LiteralValue::I64(-3))
        );
        assert_eq!(
            fold(BinaryOperator::Remainder, LiteralValue::U128(7), LiteralValue::U128(4)),
            Some(LiteralValue::U128(3))
        );
    }

    #[test]
    fn test_integer_failures_are_not_folded() {
        assert_eq!(
            fold(BinaryOperator::Add, LiteralValue::I8(127), LiteralValue::I8(1)),
            None
        );
        assert_eq!(
            fold(BinaryOperator::Divide, LiteralValue::I32(1), LiteralValue::I32(0)),
            None
        );
        assert_eq!(
            fold(BinaryOperator::Remainder, LiteralValue::U16(1), LiteralValue::U16(0)),
            None
        );
        assert_eq!(
            fold(
                BinaryOperator::Divide,
                LiteralValue::I32(i32::MIN),
                LiteralValue::I32(-1)
            ),
            None
        );
    }

    #[test]
    fn test_remainder_of_the_minimum_by_minus_one_is_zero() {
        assert_eq!(
            fold(
                BinaryOperator::Remainder,
                LiteralValue::I32(i32::MIN),
                LiteralValue::I32(-1)
            ),
            Some(LiteralValue::I32(0))
        );
    }

    #[test]
    fn test_float_arithmetic_and_non_finite_results() {
        assert_eq!(
            fold(BinaryOperator::Add, LiteralValue::F64(2.0), LiteralValue::F64(3.0)),
            Some(LiteralValue::F64(5.0))
        );
        assert_eq!(
            fold(BinaryOperator::Multiply, LiteralValue::F32(1.5), LiteralValue::F32(2.0)),
            Some(LiteralValue::F32(3.0))
        );
        assert_eq!(
            fold(BinaryOperator::Divide, LiteralValue::F64(1.0), LiteralValue::F64(0.0)),
            None
        );
        assert_eq!(
            fold(
                BinaryOperator::Multiply,
                LiteralValue::F64(f64::MAX),
                LiteralValue::F64(2.0)
            ),
            None
        );
    }

    #[test]
    fn test_float_division_and_remainder() {
        assert_eq!(
            fold(BinaryOperator::Divide, LiteralValue::F64(7.0), LiteralValue::F64(2.0)),
            Some(LiteralValue::F64(3.5))
        );
        assert_eq!(
            fold(
                BinaryOperator::Remainder,
                LiteralValue::F64(5.5),
                LiteralValue::F64(2.0)
            ),
            Some(LiteralValue::F64(1.5))
        );
        assert_eq!(
            fold(BinaryOperator::Divide, LiteralValue::F32(1.0), LiteralValue::F32(4.0)),
            Some(LiteralValue::F32(0.25))
        );
        assert_eq!(
            fold(
                BinaryOperator::Remainder,
                LiteralValue::F32(1.0),
                LiteralValue::F32(0.0)
            ),
            None
        );
    }

    #[test]
    fn test_comparisons() {
        assert_eq!(
            fold(BinaryOperator::LessThan, LiteralValue::I32(1), LiteralValue::I32(2)),
            Some(LiteralValue::Bool(true))
        );
        assert_eq!(
            fold(
                BinaryOperator::GreaterThanOrEqual,
                LiteralValue::F64(1.0),
                LiteralValue::F64(2.0)
            ),
            Some(LiteralValue::Bool(false))
        );
        assert_eq!(
            fold(BinaryOperator::Equal, LiteralValue::Char('a'), LiteralValue::Char('a')),
            Some(LiteralValue::Bool(true))
        );
        assert_eq!(
            fold(
                BinaryOperator::NotEqual,
                LiteralValue::String("a".into()),
                LiteralValue::String("b".into())
            ),
            Some(LiteralValue::Bool(true))
        );
    }

    #[test]
    fn test_booleans() {
        let cases: [(BinaryOperator, bool); 3] = [
            (BinaryOperator::And, false),
            (BinaryOperator::Or, true),
            (BinaryOperator::Xor, true),
        ];
        for (operator, expected) in cases {
            assert_eq!(
                fold(operator, LiteralValue::Bool(true), LiteralValue::Bool(false)),
                Some(LiteralValue::Bool(expected))
            );
        }
        assert_eq!(
            fold(BinaryOperator::Add, LiteralValue::Bool(true), LiteralValue::Bool(true)),
            None
        );
    }

    #[test]
    fn test_mismatched_literals_are_not_folded() {
        assert_eq!(
            fold(BinaryOperator::Add, LiteralValue::I32(1), LiteralValue::I64(1)),
            None
        );
        assert_eq!(fold(BinaryOperator::Add, LiteralValue::Unit, LiteralValue::Unit), None);
    }

    #[test]
    fn test_unary() {
        assert_eq!(
            ConstantFolding::unary(UnaryOperator::Not, &LiteralValue::Bool(true)),
            Some(LiteralValue::Bool(false))
        );
        assert_eq!(
            ConstantFolding::unary(UnaryOperator::SquareRoot, &LiteralValue::F64(9.0)),
            Some(LiteralValue::F64(3.0))
        );
        assert_eq!(
            ConstantFolding::unary(UnaryOperator::SquareRoot, &LiteralValue::F32(4.0)),
            Some(LiteralValue::F32(2.0))
        );
        assert_eq!(
            ConstantFolding::unary(UnaryOperator::SquareRoot, &LiteralValue::F64(-1.0)),
            None
        );
        assert_eq!(ConstantFolding::unary(UnaryOperator::Not, &LiteralValue::I32(1)), None);
    }

    #[test]
    fn test_float_subtraction_and_remaining_comparisons() {
        assert_eq!(
            fold(BinaryOperator::Subtract, LiteralValue::F64(5.0), LiteralValue::F64(3.0)),
            Some(LiteralValue::F64(2.0))
        );
        assert_eq!(
            fold(
                BinaryOperator::LessThanOrEqual,
                LiteralValue::I32(2),
                LiteralValue::I32(2)
            ),
            Some(LiteralValue::Bool(true))
        );
        assert_eq!(
            fold(BinaryOperator::GreaterThan, LiteralValue::I32(3), LiteralValue::I32(2)),
            Some(LiteralValue::Bool(true))
        );
        assert_eq!(
            fold(BinaryOperator::Add, LiteralValue::Char('a'), LiteralValue::Char('b')),
            None
        );
    }

    #[test]
    fn test_boolean_operators() {
        let (yes, no): (LiteralValue, LiteralValue) = (LiteralValue::Bool(true), LiteralValue::Bool(false));
        assert_eq!(
            fold(BinaryOperator::Equal, yes.clone(), no.clone()),
            Some(LiteralValue::Bool(false))
        );
        assert_eq!(
            fold(BinaryOperator::NotEqual, yes.clone(), no.clone()),
            Some(LiteralValue::Bool(true))
        );
        assert_eq!(
            fold(BinaryOperator::Xor, yes.clone(), no.clone()),
            Some(LiteralValue::Bool(true))
        );
        assert_eq!(fold(BinaryOperator::Add, yes, no), None);
    }

    #[test]
    fn test_every_operator_on_every_kind_of_literal() {
        let pairs: Vec<(LiteralValue, LiteralValue)> = vec![
            (LiteralValue::Unit, LiteralValue::Unit),
            (LiteralValue::Bool(false), LiteralValue::Bool(true)),
            (LiteralValue::I8(1), LiteralValue::I8(2)),
            (LiteralValue::I16(1), LiteralValue::I16(2)),
            (LiteralValue::I32(1), LiteralValue::I32(2)),
            (LiteralValue::I64(1), LiteralValue::I64(2)),
            (LiteralValue::I128(1), LiteralValue::I128(2)),
            (LiteralValue::U8(1), LiteralValue::U8(2)),
            (LiteralValue::U16(1), LiteralValue::U16(2)),
            (LiteralValue::U32(1), LiteralValue::U32(2)),
            (LiteralValue::U64(1), LiteralValue::U64(2)),
            (LiteralValue::U128(1), LiteralValue::U128(2)),
            (LiteralValue::F32(1.0), LiteralValue::F32(2.0)),
            (LiteralValue::F64(1.0), LiteralValue::F64(2.0)),
            (LiteralValue::Char('a'), LiteralValue::Char('b')),
            (LiteralValue::String("a".into()), LiteralValue::String("b".into())),
        ];
        for (smaller, larger) in pairs {
            for operator in BinaryOperator::ALL {
                let folded: Option<LiteralValue> = fold(operator, smaller.clone(), larger.clone());
                if let Some(LiteralValue::Bool(truth)) = folded {
                    let expected: Option<bool> = match operator {
                        BinaryOperator::LessThan | BinaryOperator::LessThanOrEqual | BinaryOperator::NotEqual => {
                            Some(true)
                        }
                        BinaryOperator::GreaterThan | BinaryOperator::GreaterThanOrEqual | BinaryOperator::Equal => {
                            Some(false)
                        }
                        _ => None,
                    };
                    if let Some(expected) = expected {
                        assert_eq!(truth, expected, "{operator:?} on {smaller:?} and {larger:?}");
                    }
                }
            }
        }
    }
}

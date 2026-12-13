use crate::error::VmError;
use crate::value::Value;
use carbide_ast::{BinaryOperator, UnaryOperator};
use carbide_types::PrimitiveType;
use std::cmp::Ordering;

/// An integer type with checked arithmetic.
trait CheckedInteger: Copy + PartialEq + Default {
    fn checked_add(self, other: Self) -> Option<Self>;
    fn checked_sub(self, other: Self) -> Option<Self>;
    fn checked_mul(self, other: Self) -> Option<Self>;
    fn checked_div(self, other: Self) -> Option<Self>;
    fn checked_rem(self, other: Self) -> Option<Self>;
}

macro_rules! implement_checked_integer {
    ($($integer:ty),*) => {$(
        impl CheckedInteger for $integer {
            fn checked_add(self, other: Self) -> Option<Self> { <$integer>::checked_add(self, other) }
            fn checked_sub(self, other: Self) -> Option<Self> { <$integer>::checked_sub(self, other) }
            fn checked_mul(self, other: Self) -> Option<Self> { <$integer>::checked_mul(self, other) }
            fn checked_div(self, other: Self) -> Option<Self> { <$integer>::checked_div(self, other) }
            fn checked_rem(self, other: Self) -> Option<Self> { <$integer>::checked_rem(self, other) }
        }
    )*};
}

implement_checked_integer!(i64, u64, i128, u128);

/// The built-in functions, applied to values whose types the checker has verified.
pub(crate) struct Arithmetic;

impl Arithmetic {
    /// Applies a built-in function of one argument. `operand` is the type of the argument.
    pub(crate) fn apply_unary(
        operator: UnaryOperator,
        operand: PrimitiveType,
        value: &Value,
    ) -> Result<Value, VmError> {
        match operator {
            UnaryOperator::Not => Ok(Value::Bool(!value.expect_bool())),
            UnaryOperator::SquareRoot => Self::square_root(operand, value),
        }
    }

    /// Applies a built-in function of two arguments. `operand` is the type of the first argument.
    pub(crate) fn apply_binary(
        operator: BinaryOperator,
        operand: PrimitiveType,
        left: &Value,
        right: &Value,
    ) -> Result<Value, VmError> {
        match operator {
            BinaryOperator::Add
            | BinaryOperator::Subtract
            | BinaryOperator::Multiply
            | BinaryOperator::Divide
            | BinaryOperator::Remainder => Self::arithmetic(operator, operand, left, right),
            BinaryOperator::LessThan
            | BinaryOperator::LessThanOrEqual
            | BinaryOperator::GreaterThan
            | BinaryOperator::GreaterThanOrEqual => Ok(Value::Bool(Self::compare(operator, left, right))),
            BinaryOperator::Equal => Ok(Value::Bool(left == right)),
            BinaryOperator::NotEqual => Ok(Value::Bool(left != right)),
            BinaryOperator::And => Ok(Value::Bool(left.expect_bool() & right.expect_bool())),
            BinaryOperator::Or => Ok(Value::Bool(left.expect_bool() | right.expect_bool())),
            BinaryOperator::Xor => Ok(Value::Bool(left.expect_bool() ^ right.expect_bool())),
        }
    }

    fn square_root(operand: PrimitiveType, value: &Value) -> Result<Value, VmError> {
        let Value::Float(number) = *value else {
            panic!("`sqrt` takes a float, found {value:?}");
        };
        if number < 0.0 {
            return Err(VmError::NegativeSquareRoot);
        }
        Ok(Value::Float(match operand {
            PrimitiveType::F32 => f64::from((number as f32).sqrt()),
            _ => number.sqrt(),
        }))
    }

    fn arithmetic(
        operator: BinaryOperator,
        operand: PrimitiveType,
        left: &Value,
        right: &Value,
    ) -> Result<Value, VmError> {
        match (left, right) {
            (Value::Int(left), Value::Int(right)) => {
                let result: i64 = Self::integer_operation(operator, *left, *right)?;
                Self::fit_signed(operand, result).map(Value::Int)
            }
            (Value::UInt(left), Value::UInt(right)) => {
                let result: u64 = Self::integer_operation(operator, *left, *right)?;
                Self::fit_unsigned(operand, result).map(Value::UInt)
            }
            (Value::Int128(left), Value::Int128(right)) => {
                Self::integer_operation(operator, *left, *right).map(Value::Int128)
            }
            (Value::UInt128(left), Value::UInt128(right)) => {
                Self::integer_operation(operator, *left, *right).map(Value::UInt128)
            }
            (Value::Float(left), Value::Float(right)) => {
                Ok(Value::Float(Self::float_operation(operator, operand, *left, *right)))
            }
            other => panic!("`{operator}` does not apply to {other:?}"),
        }
    }

    /// Computes in the widest type of the same signedness; the caller then checks that the result fits.
    fn integer_operation<T: CheckedInteger>(operator: BinaryOperator, left: T, right: T) -> Result<T, VmError> {
        let result: Option<T> = match operator {
            BinaryOperator::Add => left.checked_add(right),
            BinaryOperator::Subtract => left.checked_sub(right),
            BinaryOperator::Multiply => left.checked_mul(right),
            BinaryOperator::Divide | BinaryOperator::Remainder if right == T::default() => {
                return Err(VmError::DivideByZero)
            }
            BinaryOperator::Divide => left.checked_div(right),
            // The only failure left is `MIN % -1`, whose mathematical result is 0, as it is for the narrower widths.
            BinaryOperator::Remainder => Some(left.checked_rem(right).unwrap_or_default()),
            other => panic!("`{other}` is not an arithmetic function"),
        };
        result.ok_or(VmError::IntegerOverflow)
    }

    fn fit_signed(operand: PrimitiveType, result: i64) -> Result<i64, VmError> {
        let (minimum, maximum): (i64, i64) = match operand {
            PrimitiveType::I8 => (i64::from(i8::MIN), i64::from(i8::MAX)),
            PrimitiveType::I16 => (i64::from(i16::MIN), i64::from(i16::MAX)),
            PrimitiveType::I32 => (i64::from(i32::MIN), i64::from(i32::MAX)),
            _ => (i64::MIN, i64::MAX),
        };
        if (minimum..=maximum).contains(&result) {
            Ok(result)
        } else {
            Err(VmError::IntegerOverflow)
        }
    }

    fn fit_unsigned(operand: PrimitiveType, result: u64) -> Result<u64, VmError> {
        let maximum: u64 = match operand {
            PrimitiveType::U8 => u64::from(u8::MAX),
            PrimitiveType::U16 => u64::from(u16::MAX),
            PrimitiveType::U32 => u64::from(u32::MAX),
            _ => u64::MAX,
        };
        if result <= maximum {
            Ok(result)
        } else {
            Err(VmError::IntegerOverflow)
        }
    }

    /// Floats follow IEEE 754: dividing by zero or overflowing gives an infinity or `NaN`, not an error.
    fn float_operation(operator: BinaryOperator, operand: PrimitiveType, left: f64, right: f64) -> f64 {
        if operand == PrimitiveType::F32 {
            let (left, right): (f32, f32) = (left as f32, right as f32);
            return f64::from(Self::float_result(operator, left, right));
        }
        Self::float_result(operator, left, right)
    }

    fn float_result<T>(operator: BinaryOperator, left: T, right: T) -> T
    where
        T: std::ops::Add<Output = T>
            + std::ops::Sub<Output = T>
            + std::ops::Mul<Output = T>
            + std::ops::Div<Output = T>
            + std::ops::Rem<Output = T>,
    {
        match operator {
            BinaryOperator::Add => left + right,
            BinaryOperator::Subtract => left - right,
            BinaryOperator::Multiply => left * right,
            BinaryOperator::Divide => left / right,
            BinaryOperator::Remainder => left % right,
            other => panic!("`{other}` is not an arithmetic function"),
        }
    }

    fn compare(operator: BinaryOperator, left: &Value, right: &Value) -> bool {
        let ordering: Option<Ordering> = match (left, right) {
            (Value::Int(left), Value::Int(right)) => left.partial_cmp(right),
            (Value::UInt(left), Value::UInt(right)) => left.partial_cmp(right),
            (Value::Int128(left), Value::Int128(right)) => left.partial_cmp(right),
            (Value::UInt128(left), Value::UInt128(right)) => left.partial_cmp(right),
            (Value::Float(left), Value::Float(right)) => left.partial_cmp(right),
            (Value::Char(left), Value::Char(right)) => left.partial_cmp(right),
            other => panic!("`{operator}` does not apply to {other:?}"),
        };
        match operator {
            BinaryOperator::LessThan => ordering == Some(Ordering::Less),
            BinaryOperator::LessThanOrEqual => matches!(ordering, Some(Ordering::Less | Ordering::Equal)),
            BinaryOperator::GreaterThan => ordering == Some(Ordering::Greater),
            BinaryOperator::GreaterThanOrEqual => matches!(ordering, Some(Ordering::Greater | Ordering::Equal)),
            other => panic!("`{other}` is not a comparison"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Arithmetic;
    use crate::error::VmError;
    use crate::value::Value;
    use carbide_ast::{BinaryOperator, UnaryOperator};
    use carbide_types::PrimitiveType;

    fn binary(operator: BinaryOperator, operand: PrimitiveType, left: Value, right: Value) -> Result<Value, VmError> {
        Arithmetic::apply_binary(operator, operand, &left, &right)
    }

    #[test]
    fn test_signed_arithmetic() {
        let operand: PrimitiveType = PrimitiveType::I32;
        assert_eq!(
            binary(BinaryOperator::Add, operand, Value::Int(2), Value::Int(3)),
            Ok(Value::Int(5))
        );
        assert_eq!(
            binary(BinaryOperator::Subtract, operand, Value::Int(2), Value::Int(3)),
            Ok(Value::Int(-1))
        );
        assert_eq!(
            binary(BinaryOperator::Multiply, operand, Value::Int(-4), Value::Int(3)),
            Ok(Value::Int(-12))
        );
        assert_eq!(
            binary(BinaryOperator::Divide, operand, Value::Int(-7), Value::Int(2)),
            Ok(Value::Int(-3))
        );
        assert_eq!(
            binary(BinaryOperator::Remainder, operand, Value::Int(-7), Value::Int(2)),
            Ok(Value::Int(-1))
        );
    }

    #[test]
    fn test_signed_overflow_at_each_width() {
        let cases: [(PrimitiveType, i64); 4] = [
            (PrimitiveType::I8, i64::from(i8::MAX)),
            (PrimitiveType::I16, i64::from(i16::MAX)),
            (PrimitiveType::I32, i64::from(i32::MAX)),
            (PrimitiveType::I64, i64::MAX),
        ];
        for (operand, maximum) in cases {
            assert_eq!(
                binary(BinaryOperator::Add, operand, Value::Int(maximum), Value::Int(0)),
                Ok(Value::Int(maximum))
            );
            assert_eq!(
                binary(BinaryOperator::Add, operand, Value::Int(maximum), Value::Int(1)),
                Err(VmError::IntegerOverflow),
                "{operand:?}"
            );
        }
        assert_eq!(
            binary(
                BinaryOperator::Subtract,
                PrimitiveType::I8,
                Value::Int(-128),
                Value::Int(1)
            ),
            Err(VmError::IntegerOverflow)
        );
        assert_eq!(
            binary(
                BinaryOperator::Divide,
                PrimitiveType::I8,
                Value::Int(-128),
                Value::Int(-1)
            ),
            Err(VmError::IntegerOverflow)
        );
        assert_eq!(
            binary(
                BinaryOperator::Divide,
                PrimitiveType::I64,
                Value::Int(i64::MIN),
                Value::Int(-1)
            ),
            Err(VmError::IntegerOverflow)
        );
    }

    #[test]
    fn test_remainder_of_the_minimum_by_minus_one_is_zero_for_every_width() {
        let cases: [(PrimitiveType, Value, Value); 5] = [
            (PrimitiveType::I8, Value::Int(-128), Value::Int(-1)),
            (PrimitiveType::I32, Value::Int(i64::from(i32::MIN)), Value::Int(-1)),
            (PrimitiveType::I64, Value::Int(i64::MIN), Value::Int(-1)),
            (PrimitiveType::I128, Value::Int128(i128::MIN), Value::Int128(-1)),
            (PrimitiveType::I16, Value::Int(-32768), Value::Int(-1)),
        ];
        for (operand, minimum, minus_one) in cases {
            let expected: Value = if matches!(minimum, Value::Int128(_)) {
                Value::Int128(0)
            } else {
                Value::Int(0)
            };
            assert_eq!(
                binary(BinaryOperator::Remainder, operand, minimum, minus_one),
                Ok(expected),
                "{operand:?}"
            );
        }
    }

    #[test]
    fn test_unsigned_arithmetic_and_overflow() {
        let cases: [(PrimitiveType, u64); 4] = [
            (PrimitiveType::U8, u64::from(u8::MAX)),
            (PrimitiveType::U16, u64::from(u16::MAX)),
            (PrimitiveType::U32, u64::from(u32::MAX)),
            (PrimitiveType::U64, u64::MAX),
        ];
        for (operand, maximum) in cases {
            assert_eq!(
                binary(BinaryOperator::Add, operand, Value::UInt(maximum), Value::UInt(0)),
                Ok(Value::UInt(maximum))
            );
            assert_eq!(
                binary(BinaryOperator::Add, operand, Value::UInt(maximum), Value::UInt(1)),
                Err(VmError::IntegerOverflow),
                "{operand:?}"
            );
        }
        let operand: PrimitiveType = PrimitiveType::U8;
        assert_eq!(
            binary(BinaryOperator::Subtract, operand, Value::UInt(0), Value::UInt(1)),
            Err(VmError::IntegerOverflow)
        );
        assert_eq!(
            binary(BinaryOperator::Multiply, operand, Value::UInt(16), Value::UInt(16)),
            Err(VmError::IntegerOverflow)
        );
        assert_eq!(
            binary(BinaryOperator::Divide, operand, Value::UInt(7), Value::UInt(2)),
            Ok(Value::UInt(3))
        );
        assert_eq!(
            binary(BinaryOperator::Remainder, operand, Value::UInt(7), Value::UInt(2)),
            Ok(Value::UInt(1))
        );
    }

    #[test]
    fn test_128_bit_arithmetic_and_overflow() {
        assert_eq!(
            binary(
                BinaryOperator::Add,
                PrimitiveType::I128,
                Value::Int128(1),
                Value::Int128(2)
            ),
            Ok(Value::Int128(3))
        );
        assert_eq!(
            binary(
                BinaryOperator::Add,
                PrimitiveType::I128,
                Value::Int128(i128::MAX),
                Value::Int128(1)
            ),
            Err(VmError::IntegerOverflow)
        );
        assert_eq!(
            binary(
                BinaryOperator::Multiply,
                PrimitiveType::U128,
                Value::UInt128(3),
                Value::UInt128(4)
            ),
            Ok(Value::UInt128(12))
        );
        assert_eq!(
            binary(
                BinaryOperator::Subtract,
                PrimitiveType::U128,
                Value::UInt128(0),
                Value::UInt128(1)
            ),
            Err(VmError::IntegerOverflow)
        );
    }

    #[test]
    fn test_division_and_remainder_by_zero() {
        for operator in [BinaryOperator::Divide, BinaryOperator::Remainder] {
            assert_eq!(
                binary(operator, PrimitiveType::I32, Value::Int(1), Value::Int(0)),
                Err(VmError::DivideByZero)
            );
            assert_eq!(
                binary(operator, PrimitiveType::U8, Value::UInt(1), Value::UInt(0)),
                Err(VmError::DivideByZero)
            );
            assert_eq!(
                binary(operator, PrimitiveType::I128, Value::Int128(1), Value::Int128(0)),
                Err(VmError::DivideByZero)
            );
            assert_eq!(
                binary(operator, PrimitiveType::U128, Value::UInt128(1), Value::UInt128(0)),
                Err(VmError::DivideByZero)
            );
        }
    }

    #[test]
    fn test_float_arithmetic_follows_ieee_754() {
        let operand: PrimitiveType = PrimitiveType::F64;
        assert_eq!(
            binary(BinaryOperator::Add, operand, Value::Float(1.5), Value::Float(2.0)),
            Ok(Value::Float(3.5))
        );
        assert_eq!(
            binary(BinaryOperator::Subtract, operand, Value::Float(1.5), Value::Float(2.0)),
            Ok(Value::Float(-0.5))
        );
        assert_eq!(
            binary(BinaryOperator::Multiply, operand, Value::Float(1.5), Value::Float(2.0)),
            Ok(Value::Float(3.0))
        );
        assert_eq!(
            binary(BinaryOperator::Divide, operand, Value::Float(1.0), Value::Float(0.0)),
            Ok(Value::Float(f64::INFINITY))
        );
        assert_eq!(
            binary(BinaryOperator::Remainder, operand, Value::Float(5.5), Value::Float(2.0)),
            Ok(Value::Float(1.5))
        );
        let zero_over_zero: Result<Value, VmError> =
            binary(BinaryOperator::Divide, operand, Value::Float(0.0), Value::Float(0.0));
        assert!(matches!(zero_over_zero, Ok(Value::Float(number)) if number.is_nan()));
    }

    #[test]
    fn test_float32_arithmetic_rounds_to_32_bits() {
        let tenth: f64 = f64::from(0.1f32);
        let sum: Result<Value, VmError> = binary(
            BinaryOperator::Add,
            PrimitiveType::F32,
            Value::Float(tenth),
            Value::Float(tenth),
        );
        assert_eq!(sum, Ok(Value::Float(f64::from(0.1f32 + 0.1f32))));
        let overflowed: Result<Value, VmError> = binary(
            BinaryOperator::Multiply,
            PrimitiveType::F32,
            Value::Float(f64::from(f32::MAX)),
            Value::Float(2.0),
        );
        assert_eq!(overflowed, Ok(Value::Float(f64::INFINITY)));
    }

    #[test]
    fn test_square_root() {
        let root = |operand: PrimitiveType, number: f64| {
            Arithmetic::apply_unary(UnaryOperator::SquareRoot, operand, &Value::Float(number))
        };
        assert_eq!(root(PrimitiveType::F64, 0.0), Ok(Value::Float(0.0)));
        assert_eq!(root(PrimitiveType::F64, 16.0), Ok(Value::Float(4.0)));
        assert_eq!(
            root(PrimitiveType::F32, 2.0),
            Ok(Value::Float(f64::from(2.0f32.sqrt())))
        );
        assert_eq!(root(PrimitiveType::F64, -1.0), Err(VmError::NegativeSquareRoot));
        assert_eq!(root(PrimitiveType::F32, -0.5), Err(VmError::NegativeSquareRoot));
        assert!(matches!(root(PrimitiveType::F64, f64::NAN), Ok(Value::Float(number)) if number.is_nan()));
    }

    #[test]
    fn test_comparisons() {
        let cases: Vec<(Value, Value)> = vec![
            (Value::Int(1), Value::Int(2)),
            (Value::UInt(1), Value::UInt(2)),
            (Value::Int128(1), Value::Int128(2)),
            (Value::UInt128(1), Value::UInt128(2)),
            (Value::Float(1.0), Value::Float(2.0)),
            (Value::Char('a'), Value::Char('b')),
        ];
        for (smaller, larger) in cases {
            let ask = |operator: BinaryOperator, left: &Value, right: &Value| {
                Arithmetic::apply_binary(operator, PrimitiveType::I32, left, right) == Ok(Value::Bool(true))
            };
            assert!(ask(BinaryOperator::LessThan, &smaller, &larger));
            assert!(!ask(BinaryOperator::LessThan, &larger, &smaller));
            assert!(!ask(BinaryOperator::LessThan, &smaller, &smaller));
            assert!(ask(BinaryOperator::LessThanOrEqual, &smaller, &smaller));
            assert!(!ask(BinaryOperator::LessThanOrEqual, &larger, &smaller));
            assert!(ask(BinaryOperator::GreaterThan, &larger, &smaller));
            assert!(!ask(BinaryOperator::GreaterThan, &smaller, &smaller));
            assert!(ask(BinaryOperator::GreaterThanOrEqual, &smaller, &smaller));
            assert!(!ask(BinaryOperator::GreaterThanOrEqual, &smaller, &larger));
        }
    }

    #[test]
    fn test_comparisons_with_not_a_number_are_false() {
        let not_a_number: Value = Value::Float(f64::NAN);
        for operator in [
            BinaryOperator::LessThan,
            BinaryOperator::LessThanOrEqual,
            BinaryOperator::GreaterThan,
            BinaryOperator::GreaterThanOrEqual,
            BinaryOperator::Equal,
        ] {
            assert_eq!(
                Arithmetic::apply_binary(operator, PrimitiveType::F64, &not_a_number, &not_a_number),
                Ok(Value::Bool(false)),
                "{operator}"
            );
        }
        assert_eq!(
            Arithmetic::apply_binary(
                BinaryOperator::NotEqual,
                PrimitiveType::F64,
                &not_a_number,
                &not_a_number
            ),
            Ok(Value::Bool(true))
        );
    }

    #[test]
    fn test_equality() {
        let equal = |left: Value, right: Value| binary(BinaryOperator::Equal, PrimitiveType::Unit, left, right);
        assert_eq!(equal(Value::Unit, Value::Unit), Ok(Value::Bool(true)));
        assert_eq!(equal(Value::Int(1), Value::Int(1)), Ok(Value::Bool(true)));
        assert_eq!(
            equal(Value::String("a".into()), Value::String("b".into())),
            Ok(Value::Bool(false))
        );
        assert_eq!(
            binary(
                BinaryOperator::NotEqual,
                PrimitiveType::Char,
                Value::Char('a'),
                Value::Char('b')
            ),
            Ok(Value::Bool(true))
        );
    }

    #[test]
    fn test_boolean_functions() {
        let truth_table: [(bool, bool); 4] = [(false, false), (false, true), (true, false), (true, true)];
        for (left, right) in truth_table {
            let apply =
                |operator: BinaryOperator| binary(operator, PrimitiveType::Bool, Value::Bool(left), Value::Bool(right));
            assert_eq!(apply(BinaryOperator::And), Ok(Value::Bool(left && right)));
            assert_eq!(apply(BinaryOperator::Or), Ok(Value::Bool(left || right)));
            assert_eq!(apply(BinaryOperator::Xor), Ok(Value::Bool(left != right)));
        }
        let not = |value: bool| Arithmetic::apply_unary(UnaryOperator::Not, PrimitiveType::Bool, &Value::Bool(value));
        assert_eq!(not(true), Ok(Value::Bool(false)));
        assert_eq!(not(false), Ok(Value::Bool(true)));
    }

    #[test]
    #[should_panic(expected = "`sqrt` takes a float")]
    fn test_square_root_of_other_value_panics() {
        let _ = Arithmetic::apply_unary(UnaryOperator::SquareRoot, PrimitiveType::F64, &Value::Int(1));
    }

    #[test]
    #[should_panic(expected = "does not apply to")]
    fn test_arithmetic_on_mismatched_values_panics() {
        let _ = binary(
            BinaryOperator::Add,
            PrimitiveType::I32,
            Value::Int(1),
            Value::Bool(true),
        );
    }

    #[test]
    #[should_panic(expected = "does not apply to")]
    fn test_comparison_of_mismatched_values_panics() {
        let _ = binary(
            BinaryOperator::LessThan,
            PrimitiveType::I32,
            Value::Int(1),
            Value::Bool(true),
        );
    }

    #[test]
    #[should_panic(expected = "is not an arithmetic function")]
    fn test_integer_operation_of_a_comparison_panics() {
        let _ = Arithmetic::integer_operation(BinaryOperator::LessThan, 1i64, 2i64);
    }

    #[test]
    #[should_panic(expected = "is not an arithmetic function")]
    fn test_float_operation_of_a_comparison_panics() {
        let _ = Arithmetic::float_operation(BinaryOperator::LessThan, PrimitiveType::F64, 1.0, 2.0);
    }

    #[test]
    #[should_panic(expected = "is not a comparison")]
    fn test_comparing_with_an_arithmetic_function_panics() {
        let _ = Arithmetic::compare(BinaryOperator::Add, &Value::Int(1), &Value::Int(2));
    }
}

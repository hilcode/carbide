//! The built-in functions, applied to values whose types the checker has verified.

use crate::error::VmError;
use crate::operation::{
    ArithmeticOperation, BinaryOperation, BuiltinOperation, Comparison, FloatType, IntegerWidth, NumberType,
    UnaryOperation,
};
use crate::stack::OperandStack;
use crate::value::Value;
use std::cmp::Ordering;
use std::ops::{Add, Div, Mul, Rem, Sub};

impl ArithmeticOperation {
    fn apply_to_floats<Float>(self, left: Float, right: Float) -> Float
    where
        Float:
            Add<Output = Float> + Sub<Output = Float> + Mul<Output = Float> + Div<Output = Float> + Rem<Output = Float>,
    {
        match self {
            Self::Add => left + right,
            Self::Subtract => left - right,
            Self::Multiply => left * right,
            Self::Divide => left / right,
            Self::Remainder => left % right,
        }
    }
}

/// An integer type in which the VM computes. Narrower types compute in the 64-bit type of the same signedness, and
/// then check that the result fits.
trait CheckedInteger: Sized {
    fn compute(operation: ArithmeticOperation, left: Self, right: Self) -> Result<Self, VmError>;
}

macro_rules! implement_checked_integer {
    ($($integer:ty),+) => {$(
        impl CheckedInteger for $integer {
            fn compute(operation: ArithmeticOperation, left: Self, right: Self) -> Result<Self, VmError> {
                let result: Option<Self> = match operation {
                    ArithmeticOperation::Add => left.checked_add(right),
                    ArithmeticOperation::Subtract => left.checked_sub(right),
                    ArithmeticOperation::Multiply => left.checked_mul(right),
                    ArithmeticOperation::Divide | ArithmeticOperation::Remainder if right == 0 => {
                        return Err(VmError::DivideByZero);
                    }
                    ArithmeticOperation::Divide => left.checked_div(right),
                    // The only failure left is `MIN % -1`, whose mathematical result is 0, as it is for the
                    // narrower widths.
                    ArithmeticOperation::Remainder => Some(left.checked_rem(right).unwrap_or(0)),
                };
                result.ok_or(VmError::IntegerOverflow)
            }
        }
    )+};
}

implement_checked_integer!(i64, u64, i128, u128);

impl FloatType {
    fn arithmetic(self, operation: ArithmeticOperation, left: f64, right: f64) -> f64 {
        match self {
            Self::Float32 => f64::from(operation.apply_to_floats(left as f32, right as f32)),
            Self::Float64 => operation.apply_to_floats(left, right),
        }
    }

    /// Fails for a negative number. The root of `NaN` is `NaN`.
    fn square_root(self, number: f64) -> Result<f64, VmError> {
        if number < 0.0 {
            return Err(VmError::NegativeSquareRoot);
        }
        Ok(match self {
            Self::Float32 => f64::from((number as f32).sqrt()),
            Self::Float64 => number.sqrt(),
        })
    }
}

impl IntegerWidth {
    /// `result`, if a signed integer of this width can hold it.
    fn fit_signed(self, result: i64) -> Result<i64, VmError> {
        let fits: bool = match self {
            Self::Bits8 => i8::try_from(result).is_ok(),
            Self::Bits16 => i16::try_from(result).is_ok(),
            Self::Bits32 => i32::try_from(result).is_ok(),
            Self::Bits64 => true,
        };
        fits.then_some(result).ok_or(VmError::IntegerOverflow)
    }

    /// `result`, if an unsigned integer of this width can hold it.
    fn fit_unsigned(self, result: u64) -> Result<u64, VmError> {
        let fits: bool = match self {
            Self::Bits8 => u8::try_from(result).is_ok(),
            Self::Bits16 => u16::try_from(result).is_ok(),
            Self::Bits32 => u32::try_from(result).is_ok(),
            Self::Bits64 => true,
        };
        fits.then_some(result).ok_or(VmError::IntegerOverflow)
    }
}

impl Comparison {
    const fn holds(self, ordering: Ordering) -> bool {
        match self {
            Self::LessThan => ordering.is_lt(),
            Self::LessThanOrEqual => ordering.is_le(),
            Self::GreaterThan => ordering.is_gt(),
            Self::GreaterThanOrEqual => ordering.is_ge(),
        }
    }
}

/// Applies built-in functions.
pub(crate) struct BuiltinCall;

impl BuiltinCall {
    /// Replaces the arguments of `operation`, which are on top of `stack`, by its result.
    pub(crate) fn apply(operation: BuiltinOperation, stack: &mut OperandStack) -> Result<(), VmError> {
        let last: Value = stack.pop();
        let result: Value = match operation {
            BuiltinOperation::Unary(unary) => Self::apply_to_one(unary, &last)?,
            BuiltinOperation::Binary(binary) => Self::apply_to_two(binary, &stack.pop(), &last)?,
        };
        stack.push(result);
        Ok(())
    }

    fn apply_to_one(operation: UnaryOperation, value: &Value) -> Result<Value, VmError> {
        Ok(match operation {
            UnaryOperation::Not => Value::Bool(!value.expect_bool()),
            UnaryOperation::SquareRoot(float_type) => {
                let &Value::Float(number): &Value = value else {
                    panic!("`sqrt` takes a float, found {value:?}");
                };
                Value::float(float_type.square_root(number.get())?)
            }
        })
    }

    fn apply_to_two(operation: BinaryOperation, left: &Value, right: &Value) -> Result<Value, VmError> {
        Ok(match operation {
            BinaryOperation::Arithmetic(operation, number_type) => {
                Self::arithmetic(operation, number_type, left, right)?
            }
            BinaryOperation::Order(comparison) => {
                Value::Bool(Self::order(left, right).is_some_and(|ordering: Ordering| comparison.holds(ordering)))
            }
            BinaryOperation::Equal => Value::Bool(Self::equal(left, right)),
            BinaryOperation::NotEqual => Value::Bool(!Self::equal(left, right)),
            BinaryOperation::And => Value::Bool(left.expect_bool() && right.expect_bool()),
            BinaryOperation::Or => Value::Bool(left.expect_bool() || right.expect_bool()),
            BinaryOperation::Xor => Value::Bool(left.expect_bool() ^ right.expect_bool()),
        })
    }

    /// Integers are checked against their own width. Floats follow IEEE 754, so they never fail.
    fn arithmetic(
        operation: ArithmeticOperation,
        number_type: NumberType,
        left: &Value,
        right: &Value,
    ) -> Result<Value, VmError> {
        Ok(match (number_type, left, right) {
            (NumberType::Signed(width), &Value::Int(left), &Value::Int(right)) => {
                Value::Int(width.fit_signed(i64::compute(operation, left, right)?)?)
            }
            (NumberType::Unsigned(width), &Value::UInt(left), &Value::UInt(right)) => {
                Value::UInt(width.fit_unsigned(u64::compute(operation, left, right)?)?)
            }
            (NumberType::Int128, &Value::Int128(left), &Value::Int128(right)) => {
                Value::Int128(i128::compute(operation, left, right)?)
            }
            (NumberType::UInt128, &Value::UInt128(left), &Value::UInt128(right)) => {
                Value::UInt128(u128::compute(operation, left, right)?)
            }
            (NumberType::Float(float_type), &Value::Float(left), &Value::Float(right)) => {
                Value::float(float_type.arithmetic(operation, left.get(), right.get()))
            }
            _ => panic!("arithmetic does not apply to {left:?} and {right:?}"),
        })
    }

    /// Whether two values of one primitive type are the same. Floats follow IEEE 754, so a `NaN` equals nothing.
    fn equal(left: &Value, right: &Value) -> bool {
        match (left, right) {
            (Value::Void, Value::Void) => true,
            (Value::Bool(left), Value::Bool(right)) => left == right,
            (Value::Int(left), Value::Int(right)) => left == right,
            (Value::UInt(left), Value::UInt(right)) => left == right,
            (Value::Int128(left), Value::Int128(right)) => left == right,
            (Value::UInt128(left), Value::UInt128(right)) => left == right,
            (Value::Float(left), Value::Float(right)) => left == right,
            (Value::Char(left), Value::Char(right)) => left == right,
            (Value::String(left), Value::String(right)) => left == right,
            _ => panic!("{left:?} and {right:?} cannot be compared"),
        }
    }

    /// How two numbers or characters compare. A `NaN` has no order.
    fn order(left: &Value, right: &Value) -> Option<Ordering> {
        match (left, right) {
            (Value::Int(left), Value::Int(right)) => left.partial_cmp(right),
            (Value::UInt(left), Value::UInt(right)) => left.partial_cmp(right),
            (Value::Int128(left), Value::Int128(right)) => left.partial_cmp(right),
            (Value::UInt128(left), Value::UInt128(right)) => left.partial_cmp(right),
            (Value::Float(left), Value::Float(right)) => left.partial_cmp(right),
            (Value::Char(left), Value::Char(right)) => left.partial_cmp(right),
            _ => panic!("there is no order between {left:?} and {right:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::StackLimit;
    use carbide_types::{Builtin, PrimitiveType};

    impl BuiltinCall {
        fn evaluate(builtin: Builtin, operand_type: PrimitiveType, arguments: &[Value]) -> Result<Value, VmError> {
            let mut stack: OperandStack = OperandStack::default();
            stack.prepare(StackLimit::new(arguments.len(), 1));
            for argument in arguments {
                stack.push(argument.clone());
            }
            let operation: BuiltinOperation =
                BuiltinOperation::of(builtin, operand_type).expect("the built-in function takes this type");
            BuiltinCall::apply(operation, &mut stack).map(|()| stack.pop())
        }

        /// Values of `operand_type` that are the most likely to make an operation fail.
        fn hostile_values(operand_type: PrimitiveType) -> Vec<Value> {
            match operand_type {
                PrimitiveType::Void => vec![Value::Void],
                PrimitiveType::Bool => vec![Value::Bool(false), Value::Bool(true)],
                PrimitiveType::I8 | PrimitiveType::I16 | PrimitiveType::I32 | PrimitiveType::I64 => {
                    [i64::MIN, -1, 0, i64::MAX].map(Value::Int).to_vec()
                }
                PrimitiveType::I128 => [i128::MIN, -1, 0, i128::MAX].map(Value::Int128).to_vec(),
                PrimitiveType::U8 | PrimitiveType::U16 | PrimitiveType::U32 | PrimitiveType::U64 => {
                    [0, 1, u64::MAX].map(Value::UInt).to_vec()
                }
                PrimitiveType::U128 => [0, 1, u128::MAX].map(Value::UInt128).to_vec(),
                PrimitiveType::F32 | PrimitiveType::F64 => [f64::MIN, -1.0, 0.0, f64::MAX, f64::INFINITY, f64::NAN]
                    .map(Value::float)
                    .to_vec(),
                PrimitiveType::Char => vec![Value::Char('a')],
                PrimitiveType::String => vec![Value::String("a".into())],
            }
        }
    }

    /// A failure of an operation that says it cannot fail would have no node recorded for it.
    #[test]
    fn test_exactly_the_operations_that_can_fail_give_errors() {
        for builtin in Builtin::all() {
            for operand_type in PrimitiveType::all() {
                let Some(operation): Option<BuiltinOperation> = BuiltinOperation::of(builtin, operand_type) else {
                    continue;
                };
                let values: Vec<Value> = BuiltinCall::hostile_values(operand_type);
                let argument_lists: Vec<Vec<Value>> = match operation {
                    BuiltinOperation::Unary(_) => values.iter().map(|value: &Value| vec![value.clone()]).collect(),
                    BuiltinOperation::Binary(_) => values
                        .iter()
                        .flat_map(|left: &Value| values.iter().map(|right: &Value| vec![left.clone(), right.clone()]))
                        .collect(),
                };
                let gives_an_error: bool = argument_lists
                    .iter()
                    .any(|arguments: &Vec<Value>| BuiltinCall::evaluate(builtin, operand_type, arguments).is_err());
                assert_eq!(gives_an_error, operation.can_fail(), "{builtin} {operand_type:?}");
            }
        }
    }

    #[test]
    fn test_integers_overflow_at_their_own_width() {
        let signed: [(PrimitiveType, i64, i64); 4] = [
            (PrimitiveType::I8, i64::from(i8::MIN), i64::from(i8::MAX)),
            (PrimitiveType::I16, i64::from(i16::MIN), i64::from(i16::MAX)),
            (PrimitiveType::I32, i64::from(i32::MIN), i64::from(i32::MAX)),
            (PrimitiveType::I64, i64::MIN, i64::MAX),
        ];
        for (operand_type, minimum, maximum) in signed {
            let one: Value = Value::Int(1);
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Add, operand_type, &[Value::Int(maximum), one.clone()]),
                Err(VmError::IntegerOverflow)
            );
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Subtract, operand_type, &[Value::Int(minimum), one.clone()]),
                Err(VmError::IntegerOverflow)
            );
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Multiply, operand_type, &[Value::Int(maximum), Value::Int(2)]),
                Err(VmError::IntegerOverflow)
            );
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Divide, operand_type, &[Value::Int(minimum), Value::Int(-1)]),
                Err(VmError::IntegerOverflow)
            );
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Remainder, operand_type, &[Value::Int(minimum), Value::Int(-1)]),
                Ok(Value::Int(0))
            );
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Add, operand_type, &[Value::Int(maximum - 1), one]),
                Ok(Value::Int(maximum))
            );
        }
        let unsigned: [(PrimitiveType, u64); 4] = [
            (PrimitiveType::U8, u64::from(u8::MAX)),
            (PrimitiveType::U16, u64::from(u16::MAX)),
            (PrimitiveType::U32, u64::from(u32::MAX)),
            (PrimitiveType::U64, u64::MAX),
        ];
        for (operand_type, maximum) in unsigned {
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Add, operand_type, &[Value::UInt(maximum), Value::UInt(1)]),
                Err(VmError::IntegerOverflow)
            );
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Subtract, operand_type, &[Value::UInt(0), Value::UInt(1)]),
                Err(VmError::IntegerOverflow)
            );
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Add, operand_type, &[Value::UInt(maximum - 1), Value::UInt(1)]),
                Ok(Value::UInt(maximum))
            );
        }
    }

    #[test]
    fn test_128_bit_integers() {
        let cases: [(PrimitiveType, Value, Value, Value); 2] = [
            (
                PrimitiveType::I128,
                Value::Int128(i128::MAX),
                Value::Int128(1),
                Value::Int128(0),
            ),
            (
                PrimitiveType::U128,
                Value::UInt128(u128::MAX),
                Value::UInt128(1),
                Value::UInt128(0),
            ),
        ];
        for (operand_type, maximum, one, zero) in cases {
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Add, operand_type, &[maximum.clone(), one.clone()]),
                Err(VmError::IntegerOverflow)
            );
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Multiply, operand_type, &[maximum.clone(), one.clone()]),
                Ok(maximum)
            );
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Divide, operand_type, &[one.clone(), zero.clone()]),
                Err(VmError::DivideByZero)
            );
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Remainder, operand_type, &[one, zero]),
                Err(VmError::DivideByZero)
            );
        }
    }

    #[test]
    fn test_floats_follow_ieee_754() {
        let operand_type: PrimitiveType = PrimitiveType::F64;
        let cases: [(Builtin, f64); 5] = [
            (Builtin::Add, 7.5),
            (Builtin::Subtract, 3.5),
            (Builtin::Multiply, 11.0),
            (Builtin::Divide, 2.75),
            (Builtin::Remainder, 1.5),
        ];
        for (builtin, expected) in cases {
            assert_eq!(
                BuiltinCall::evaluate(builtin, operand_type, &[Value::float(5.5), Value::float(2.0)]),
                Ok(Value::float(expected))
            );
        }
        assert_eq!(
            BuiltinCall::evaluate(Builtin::Divide, operand_type, &[Value::float(1.0), Value::float(0.0)]),
            Ok(Value::float(f64::INFINITY))
        );
        let maximum: Value = Value::float(f64::from(f32::MAX));
        assert_eq!(
            BuiltinCall::evaluate(Builtin::Add, PrimitiveType::F32, &[maximum.clone(), maximum]),
            Ok(Value::float(f64::INFINITY))
        );
    }

    #[test]
    fn test_square_roots() {
        let root: fn(PrimitiveType, f64) -> Result<Value, VmError> = |operand_type: PrimitiveType, number: f64| {
            BuiltinCall::evaluate(Builtin::SquareRoot, operand_type, &[Value::float(number)])
        };
        assert_eq!(root(PrimitiveType::F64, 16.0), Ok(Value::float(4.0)));
        assert_eq!(root(PrimitiveType::F64, 0.0), Ok(Value::float(0.0)));
        assert_eq!(
            root(PrimitiveType::F32, 2.0),
            Ok(Value::float(f64::from(2.0_f32.sqrt())))
        );
        assert_eq!(root(PrimitiveType::F64, -1.0), Err(VmError::NegativeSquareRoot));
        assert!(matches!(root(PrimitiveType::F64, f64::NAN), Ok(Value::Float(result)) if result.get().is_nan()));
    }

    #[test]
    fn test_comparisons_of_every_ordered_kind_of_value() {
        let cases: [(PrimitiveType, Value, Value); 6] = [
            (PrimitiveType::I64, Value::Int(1), Value::Int(2)),
            (PrimitiveType::U64, Value::UInt(1), Value::UInt(2)),
            (PrimitiveType::I128, Value::Int128(1), Value::Int128(2)),
            (PrimitiveType::U128, Value::UInt128(1), Value::UInt128(2)),
            (PrimitiveType::F64, Value::float(1.0), Value::float(2.0)),
            (PrimitiveType::Char, Value::Char('a'), Value::Char('b')),
        ];
        let builtins: [(Builtin, [bool; 3]); 4] = [
            (Builtin::LessThan, [true, false, false]),
            (Builtin::LessThanOrEqual, [true, true, false]),
            (Builtin::GreaterThan, [false, false, true]),
            (Builtin::GreaterThanOrEqual, [false, true, true]),
        ];
        for (operand_type, smaller, larger) in cases {
            for (builtin, expected) in builtins {
                let pairs: [[Value; 2]; 3] = [
                    [smaller.clone(), larger.clone()],
                    [smaller.clone(), smaller.clone()],
                    [larger.clone(), smaller.clone()],
                ];
                for (pair, holds) in pairs.iter().zip(expected) {
                    assert_eq!(
                        BuiltinCall::evaluate(builtin, operand_type, pair),
                        Ok(Value::Bool(holds))
                    );
                }
            }
        }
    }

    #[test]
    fn test_equality_of_every_primitive_kind_of_value() {
        let cases: [(PrimitiveType, Value, Value); 8] = [
            (PrimitiveType::Bool, Value::Bool(false), Value::Bool(true)),
            (PrimitiveType::I64, Value::Int(1), Value::Int(2)),
            (PrimitiveType::U64, Value::UInt(1), Value::UInt(2)),
            (PrimitiveType::I128, Value::Int128(1), Value::Int128(2)),
            (PrimitiveType::U128, Value::UInt128(1), Value::UInt128(2)),
            (PrimitiveType::F64, Value::float(1.0), Value::float(2.0)),
            (PrimitiveType::Char, Value::Char('a'), Value::Char('b')),
            (
                PrimitiveType::String,
                Value::String("a".into()),
                Value::String("b".into()),
            ),
        ];
        for (operand_type, value, other) in cases {
            for (right, same) in [(value.clone(), true), (other, false)] {
                let pair: [Value; 2] = [value.clone(), right];
                assert_eq!(
                    BuiltinCall::evaluate(Builtin::Equal, operand_type, &pair),
                    Ok(Value::Bool(same))
                );
                assert_eq!(
                    BuiltinCall::evaluate(Builtin::NotEqual, operand_type, &pair),
                    Ok(Value::Bool(!same))
                );
            }
        }
        assert_eq!(
            BuiltinCall::evaluate(Builtin::Equal, PrimitiveType::Void, &[Value::Void, Value::Void]),
            Ok(Value::Bool(true))
        );
    }

    #[test]
    #[should_panic(expected = "cannot be compared")]
    fn test_comparing_values_of_different_kinds_panics() {
        BuiltinCall::evaluate(Builtin::Equal, PrimitiveType::I32, &[Value::Int(1), Value::Void]).unwrap();
    }

    #[test]
    fn test_not_a_number_has_no_order_and_equals_nothing() {
        let pair: [Value; 2] = [Value::float(f64::NAN), Value::float(f64::NAN)];
        let cases: [(Builtin, bool); 4] = [
            (Builtin::LessThanOrEqual, false),
            (Builtin::GreaterThanOrEqual, false),
            (Builtin::Equal, false),
            (Builtin::NotEqual, true),
        ];
        for (builtin, expected) in cases {
            assert_eq!(
                BuiltinCall::evaluate(builtin, PrimitiveType::F64, &pair),
                Ok(Value::Bool(expected))
            );
        }
    }

    #[test]
    fn test_boolean_functions() {
        for (left, right) in [(false, false), (false, true), (true, false), (true, true)] {
            let pair: [Value; 2] = [Value::Bool(left), Value::Bool(right)];
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Xor, PrimitiveType::Bool, &pair),
                Ok(Value::Bool(left != right))
            );
            assert_eq!(
                BuiltinCall::evaluate(Builtin::Not, PrimitiveType::Bool, &pair[..1]),
                Ok(Value::Bool(!left))
            );
        }
    }

    #[test]
    #[should_panic(expected = "`sqrt` takes a float")]
    fn test_square_root_of_another_value_panics() {
        BuiltinCall::evaluate(Builtin::SquareRoot, PrimitiveType::F64, &[Value::Void]).unwrap();
    }

    #[test]
    #[should_panic(expected = "arithmetic does not apply")]
    fn test_arithmetic_on_other_values_panics() {
        BuiltinCall::evaluate(Builtin::Add, PrimitiveType::I32, &[Value::Void, Value::Void]).unwrap();
    }

    #[test]
    #[should_panic(expected = "there is no order")]
    fn test_ordering_other_values_panics() {
        BuiltinCall::evaluate(Builtin::LessThan, PrimitiveType::I32, &[Value::Void, Value::Void]).unwrap();
    }
}

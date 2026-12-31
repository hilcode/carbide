//! What a built-in instruction does: an operation together with what it has to know about its operands, so that no
//! instruction can ask for an operation that does not exist for them.

use carbide_types::{Arity, Builtin, OperandRule, PrimitiveType};

/// The width of an integer of at most 64 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegerWidth {
    Bits8,
    Bits16,
    Bits32,
    Bits64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloatType {
    Float32,
    Float64,
}

/// The type of the numbers that arithmetic works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberType {
    Signed(IntegerWidth),
    Int128,
    Unsigned(IntegerWidth),
    UInt128,
    Float(FloatType),
}

impl NumberType {
    const fn of(primitive_type: PrimitiveType) -> Option<Self> {
        Some(match primitive_type {
            PrimitiveType::I8 => Self::Signed(IntegerWidth::Bits8),
            PrimitiveType::I16 => Self::Signed(IntegerWidth::Bits16),
            PrimitiveType::I32 => Self::Signed(IntegerWidth::Bits32),
            PrimitiveType::I64 => Self::Signed(IntegerWidth::Bits64),
            PrimitiveType::I128 => Self::Int128,
            PrimitiveType::U8 => Self::Unsigned(IntegerWidth::Bits8),
            PrimitiveType::U16 => Self::Unsigned(IntegerWidth::Bits16),
            PrimitiveType::U32 => Self::Unsigned(IntegerWidth::Bits32),
            PrimitiveType::U64 => Self::Unsigned(IntegerWidth::Bits64),
            PrimitiveType::U128 => Self::UInt128,
            PrimitiveType::F32 => Self::Float(FloatType::Float32),
            PrimitiveType::F64 => Self::Float(FloatType::Float64),
            PrimitiveType::Void | PrimitiveType::Bool | PrimitiveType::Char | PrimitiveType::String => return None,
        })
    }

    const fn float_type(self) -> Option<FloatType> {
        match self {
            Self::Float(float_type) => Some(float_type),
            Self::Signed(_) | Self::Int128 | Self::Unsigned(_) | Self::UInt128 => None,
        }
    }
}

/// A built-in function that computes a number from two numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArithmeticOperation {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
}

/// A built-in function that tells how two numbers or characters are ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Comparison {
    LessThan,
    LessThanOrEqual,
    GreaterThan,
    GreaterThanOrEqual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOperation {
    Not,
    SquareRoot(FloatType),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOperation {
    Arithmetic(ArithmeticOperation, NumberType),
    Order(Comparison),
    Equal,
    NotEqual,
    /// `and` of two arguments that have been evaluated, for `map` and `fold`. A call of `and` is a branch instead,
    /// because it does not always need its second argument.
    And,
    /// Like `And`, for `or`.
    Or,
    Xor,
}

/// A built-in function as an instruction applies it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinOperation {
    Unary(UnaryOperation),
    Binary(BinaryOperation),
}

impl BuiltinOperation {
    /// The operation that applies `builtin` to arguments of the type `operand_type`, or `None` if `builtin` does not
    /// take that type.
    #[must_use]
    pub fn of(builtin: Builtin, operand_type: PrimitiveType) -> Option<Self> {
        if !OperandRule::of(builtin).accepts(operand_type) {
            return None;
        }
        match builtin {
            Builtin::Add => Self::arithmetic(ArithmeticOperation::Add, operand_type),
            Builtin::Subtract => Self::arithmetic(ArithmeticOperation::Subtract, operand_type),
            Builtin::Multiply => Self::arithmetic(ArithmeticOperation::Multiply, operand_type),
            Builtin::Divide => Self::arithmetic(ArithmeticOperation::Divide, operand_type),
            Builtin::Remainder => Self::arithmetic(ArithmeticOperation::Remainder, operand_type),
            Builtin::SquareRoot => NumberType::of(operand_type)
                .and_then(NumberType::float_type)
                .map(|float_type: FloatType| Self::Unary(UnaryOperation::SquareRoot(float_type))),
            Builtin::LessThan => Some(Self::order(Comparison::LessThan)),
            Builtin::LessThanOrEqual => Some(Self::order(Comparison::LessThanOrEqual)),
            Builtin::GreaterThan => Some(Self::order(Comparison::GreaterThan)),
            Builtin::GreaterThanOrEqual => Some(Self::order(Comparison::GreaterThanOrEqual)),
            Builtin::Equal => Some(Self::Binary(BinaryOperation::Equal)),
            Builtin::NotEqual => Some(Self::Binary(BinaryOperation::NotEqual)),
            Builtin::Xor => Some(Self::Binary(BinaryOperation::Xor)),
            Builtin::Not => Some(Self::Unary(UnaryOperation::Not)),
            Builtin::And => Some(Self::Binary(BinaryOperation::And)),
            Builtin::Or => Some(Self::Binary(BinaryOperation::Or)),
        }
    }

    /// `operation` on numbers of the type `operand_type`, or `None` if it is not a type of numbers.
    fn arithmetic(operation: ArithmeticOperation, operand_type: PrimitiveType) -> Option<Self> {
        NumberType::of(operand_type)
            .map(|number_type: NumberType| Self::Binary(BinaryOperation::Arithmetic(operation, number_type)))
    }

    const fn order(comparison: Comparison) -> Self {
        Self::Binary(BinaryOperation::Order(comparison))
    }

    /// Whether applying the operation can give a `VmError`. Floating-point arithmetic cannot.
    #[must_use]
    pub(crate) const fn can_fail(self) -> bool {
        match self {
            Self::Unary(UnaryOperation::SquareRoot(_)) => true,
            Self::Binary(BinaryOperation::Arithmetic(_, number_type)) => !matches!(number_type, NumberType::Float(_)),
            Self::Unary(UnaryOperation::Not)
            | Self::Binary(
                BinaryOperation::Order(_)
                | BinaryOperation::Equal
                | BinaryOperation::NotEqual
                | BinaryOperation::And
                | BinaryOperation::Or
                | BinaryOperation::Xor,
            ) => false,
        }
    }

    /// How many arguments the operation takes.
    #[must_use]
    pub const fn arity(self) -> Arity {
        match self {
            Self::Unary(_) => Arity::ONE,
            Self::Binary(_) => Arity::TWO,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_only_integer_arithmetic_and_square_roots_can_fail() {
        let cases: [(Builtin, PrimitiveType, bool); 6] = [
            (Builtin::Add, PrimitiveType::I32, true),
            (Builtin::Divide, PrimitiveType::U128, true),
            (Builtin::Divide, PrimitiveType::F64, false),
            (Builtin::SquareRoot, PrimitiveType::F32, true),
            (Builtin::LessThan, PrimitiveType::I32, false),
            (Builtin::Not, PrimitiveType::Bool, false),
        ];
        for (builtin, operand_type, expected) in cases {
            let operation: BuiltinOperation = BuiltinOperation::of(builtin, operand_type).unwrap();
            assert_eq!(operation.can_fail(), expected, "{builtin} {operand_type:?}");
        }
    }

    #[test]
    fn test_only_numbers_have_a_number_type_and_only_floats_a_float_type() {
        assert_eq!(NumberType::of(PrimitiveType::Char), None);
        assert_eq!(NumberType::Int128.float_type(), None);
        assert_eq!(
            NumberType::Float(FloatType::Float32).float_type(),
            Some(FloatType::Float32)
        );
    }

    #[test]
    fn test_there_is_no_operation_for_a_type_that_the_function_does_not_take() {
        let refused: [(Builtin, PrimitiveType); 6] = [
            (Builtin::Add, PrimitiveType::Bool),
            (Builtin::SquareRoot, PrimitiveType::I32),
            (Builtin::SquareRoot, PrimitiveType::Char),
            (Builtin::LessThan, PrimitiveType::String),
            (Builtin::Not, PrimitiveType::I32),
            (Builtin::Xor, PrimitiveType::Void),
        ];
        for (builtin, operand_type) in refused {
            assert_eq!(
                BuiltinOperation::of(builtin, operand_type),
                None,
                "{builtin} {operand_type:?}"
            );
        }
    }

    #[test]
    fn test_every_accepted_call_has_an_operation_of_the_same_arity() {
        for builtin in Builtin::all() {
            for operand_type in PrimitiveType::all() {
                let operation: Option<BuiltinOperation> = BuiltinOperation::of(builtin, operand_type);
                let expected: Option<Arity> = OperandRule::of(builtin).accepts(operand_type).then(|| builtin.arity());
                assert_eq!(
                    operation.map(BuiltinOperation::arity),
                    expected,
                    "{builtin} {operand_type:?}"
                );
            }
        }
    }
}

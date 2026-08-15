use crate::child_count::ChildCount;
use crate::name::FunctionName;

/// The functions that the VM implements directly, operators among them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Builtin {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    SquareRoot,
    LessThan,
    LessThanOrEqual,
    GreaterThan,
    GreaterThanOrEqual,
    Equal,
    NotEqual,
    And,
    Or,
    Xor,
    Not,
}

impl Builtin {
    /// How many arguments the builtin takes, and so how many children a call to it has.
    #[must_use]
    pub const fn arity(self) -> ChildCount {
        match self {
            Self::SquareRoot | Self::Not => ChildCount::ONE,
            Self::Add
            | Self::Subtract
            | Self::Multiply
            | Self::Divide
            | Self::Remainder
            | Self::LessThan
            | Self::LessThanOrEqual
            | Self::GreaterThan
            | Self::GreaterThanOrEqual
            | Self::Equal
            | Self::NotEqual
            | Self::And
            | Self::Or
            | Self::Xor => ChildCount::TWO,
        }
    }
}

/// What a call node calls.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Callee {
    Function(FunctionName),
    Builtin(Builtin),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_builtin_arity() {
        assert_eq!(Builtin::Not.arity(), ChildCount::ONE);
        assert_eq!(Builtin::SquareRoot.arity(), ChildCount::ONE);
        assert_eq!(Builtin::Add.arity(), ChildCount::TWO);
        assert_eq!(Builtin::Xor.arity(), ChildCount::TWO);
        assert_eq!(Builtin::GreaterThanOrEqual.arity(), ChildCount::TWO);
    }
}

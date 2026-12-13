use crate::child_count::ChildCount;
use crate::name::FunctionName;
use std::fmt::Display;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;

/// A function that the VM implements directly. Programs cannot define one; the set only grows with the language.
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
    /// Every built-in function.
    pub const ALL: [Self; 16] = [
        Self::Add,
        Self::Subtract,
        Self::Multiply,
        Self::Divide,
        Self::Remainder,
        Self::SquareRoot,
        Self::LessThan,
        Self::LessThanOrEqual,
        Self::GreaterThan,
        Self::GreaterThanOrEqual,
        Self::Equal,
        Self::NotEqual,
        Self::And,
        Self::Or,
        Self::Xor,
        Self::Not,
    ];

    /// The name by which source text calls this function.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Subtract => "-",
            Self::Multiply => "*",
            Self::Divide => "/",
            Self::Remainder => "%",
            Self::SquareRoot => "sqrt",
            Self::LessThan => "<",
            Self::LessThanOrEqual => "<=",
            Self::GreaterThan => ">",
            Self::GreaterThanOrEqual => ">=",
            Self::Equal => "=",
            Self::NotEqual => "!=",
            Self::And => "and",
            Self::Or => "or",
            Self::Xor => "xor",
            Self::Not => "not",
        }
    }

    /// How many arguments the function takes, and so how many children a call to it has.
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

    /// The built-in function that source text calls `name`, if there is one.
    #[must_use]
    pub fn from_name(name: &FunctionName) -> Option<Self> {
        Self::ALL.into_iter().find(|builtin: &Self| *name == *builtin.name())
    }
}

impl Display for Builtin {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::Builtin;
    use crate::child_count::ChildCount;
    use crate::name::FunctionName;

    #[test]
    fn test_arity() {
        assert_eq!(Builtin::Not.arity(), ChildCount::ONE);
        assert_eq!(Builtin::SquareRoot.arity(), ChildCount::ONE);
        assert_eq!(Builtin::Add.arity(), ChildCount::TWO);
        assert_eq!(Builtin::Xor.arity(), ChildCount::TWO);
        assert_eq!(Builtin::GreaterThanOrEqual.arity(), ChildCount::TWO);
    }

    #[test]
    fn test_names_round_trip() {
        for builtin in Builtin::ALL {
            assert_eq!(Builtin::from_name(&FunctionName::new(builtin.name())), Some(builtin));
            assert_eq!(builtin.to_string(), builtin.name());
        }
    }

    #[test]
    fn test_unknown_names() {
        for name in ["main", "square", "<>", "", "Add"] {
            assert_eq!(Builtin::from_name(&FunctionName::new(name)), None, "{name}");
        }
    }
}

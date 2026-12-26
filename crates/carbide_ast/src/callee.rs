use crate::arity::Arity;
use crate::name::FunctionName;
use std::fmt::{Display, Formatter, Result as FmtResult};

/// Defines `Builtin` with the list of all of its variants and the name of each, so that none can be left out.
macro_rules! define_builtins {
    ($($variant:ident => $name:literal;)+) => {
        /// The functions that the VM implements directly, operators among them.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Builtin {
            $($variant),+
        }

        impl Builtin {
            const ALL: [Self; [$(Self::$variant),+].len()] = [$(Self::$variant),+];

            /// The name by which source text calls this function.
            const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name),+
                }
            }
        }
    };
}

define_builtins! {
    Add => "+";
    Subtract => "-";
    Multiply => "*";
    Divide => "/";
    Remainder => "%";
    SquareRoot => "sqrt";
    LessThan => "<";
    LessThanOrEqual => "<=";
    GreaterThan => ">";
    GreaterThanOrEqual => ">=";
    Equal => "==";
    NotEqual => "!=";
    And => "and";
    Or => "or";
    Xor => "xor";
    Not => "not";
}

impl Builtin {
    /// The built-in function that source text calls `name`, if there is one.
    #[must_use]
    pub fn from_name(name: &FunctionName) -> Option<Self> {
        Self::ALL.into_iter().find(|builtin: &Self| *name == *builtin.name())
    }

    /// How many arguments the builtin takes, and so how many children a call to it has.
    #[must_use]
    pub const fn arity(self) -> Arity {
        match self {
            Self::SquareRoot | Self::Not => Arity::ONE,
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
            | Self::Xor => Arity::TWO,
        }
    }
}

impl Display for Builtin {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(self.name())
    }
}

/// What a call node calls.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Callee {
    Function(FunctionName),
    Builtin(Builtin),
}

/// The name, as source text writes it.
impl Display for Callee {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::Function(name) => name.fmt(formatter),
            Self::Builtin(builtin) => builtin.fmt(formatter),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_builtins_are_found_by_the_name_they_are_shown_with() {
        for builtin in Builtin::ALL {
            let name: FunctionName = FunctionName::new(builtin.to_string()).unwrap();
            assert_eq!(Builtin::from_name(&name), Some(builtin));
        }
        assert_eq!(Builtin::from_name(&FunctionName::new("=").unwrap()), None);
    }

    #[test]
    fn test_callee_is_shown_by_its_name() {
        let function: Callee = Callee::Function(FunctionName::new("area").unwrap());
        assert_eq!(function.to_string(), "area");
        assert_eq!(Callee::Builtin(Builtin::Add).to_string(), "+");
    }

    #[test]
    fn test_builtin_arity() {
        assert_eq!(Builtin::Not.arity(), Arity::ONE);
        assert_eq!(Builtin::SquareRoot.arity(), Arity::ONE);
        assert_eq!(Builtin::Add.arity(), Arity::TWO);
        assert_eq!(Builtin::Xor.arity(), Arity::TWO);
        assert_eq!(Builtin::GreaterThanOrEqual.arity(), Arity::TWO);
    }
}

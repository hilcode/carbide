use carbide_types::{Builtin, CollectionFunction, FunctionName};
use std::fmt::{Display, Formatter, Result as FmtResult};

/// What a call node calls, and what `map` and `fold` apply.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Callee {
    Function(FunctionName),
    Builtin(Builtin),
    Collection(CollectionFunction),
}

/// The name, as source text writes it.
impl Display for Callee {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::Function(name) => name.fmt(formatter),
            Self::Builtin(builtin) => builtin.fmt(formatter),
            Self::Collection(function) => function.fmt(formatter),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_callee_is_shown_by_its_name() {
        let function: Callee = Callee::Function(FunctionName::new("area").unwrap());
        assert_eq!(function.to_string(), "area");
        assert_eq!(Callee::Builtin(Builtin::Add).to_string(), "+");
        assert_eq!(
            Callee::Collection(CollectionFunction::ListSize).to_string(),
            "List::size"
        );
    }
}

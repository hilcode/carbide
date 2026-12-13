use crate::child_count::ChildCount;
use crate::name::FunctionName;
use std::fmt::Display;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;

/// An operator of one operand, such as `not`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnaryOperator {
    SquareRoot,
    Not,
}

impl UnaryOperator {
    /// Every unary operator.
    pub const ALL: [Self; 2] = [Self::SquareRoot, Self::Not];

    /// The name by which source text calls this operator.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::SquareRoot => "sqrt",
            Self::Not => "not",
        }
    }

    /// The unary operator that source text calls `name`, if there is one.
    #[must_use]
    pub fn from_name(name: &FunctionName) -> Option<Self> {
        Self::ALL.into_iter().find(|operator: &Self| *name == *operator.name())
    }
}

impl Display for UnaryOperator {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(self.name())
    }
}

/// An operator of two operands, such as `+`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinaryOperator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    LessThan,
    LessThanOrEqual,
    GreaterThan,
    GreaterThanOrEqual,
    Equal,
    NotEqual,
    And,
    Or,
    Xor,
}

impl BinaryOperator {
    /// Every binary operator.
    pub const ALL: [Self; 14] = [
        Self::Add,
        Self::Subtract,
        Self::Multiply,
        Self::Divide,
        Self::Remainder,
        Self::LessThan,
        Self::LessThanOrEqual,
        Self::GreaterThan,
        Self::GreaterThanOrEqual,
        Self::Equal,
        Self::NotEqual,
        Self::And,
        Self::Or,
        Self::Xor,
    ];

    /// The name by which source text calls this operator.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Subtract => "-",
            Self::Multiply => "*",
            Self::Divide => "/",
            Self::Remainder => "%",
            Self::LessThan => "<",
            Self::LessThanOrEqual => "<=",
            Self::GreaterThan => ">",
            Self::GreaterThanOrEqual => ">=",
            Self::Equal => "==",
            Self::NotEqual => "!=",
            Self::And => "and",
            Self::Or => "or",
            Self::Xor => "xor",
        }
    }

    /// The binary operator that source text calls `name`, if there is one.
    #[must_use]
    pub fn from_name(name: &FunctionName) -> Option<Self> {
        Self::ALL.into_iter().find(|operator: &Self| *name == *operator.name())
    }
}

impl Display for BinaryOperator {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(self.name())
    }
}

/// A function on primitive values that the VM implements directly, such as `+` or `not`. Programs cannot define one;
/// the set only grows with the language. An operator has a fixed number of operands, which its variant records, so
/// code that runs one never has to check the count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operator {
    Unary(UnaryOperator),
    Binary(BinaryOperator),
}

impl Operator {
    /// The name by which source text calls this operator.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unary(operator) => operator.name(),
            Self::Binary(operator) => operator.name(),
        }
    }

    /// How many operands the operator takes, and so how many children a call to it has.
    #[must_use]
    pub const fn arity(self) -> ChildCount {
        match self {
            Self::Unary(_) => ChildCount::ONE,
            Self::Binary(_) => ChildCount::TWO,
        }
    }

    /// The operator that source text calls `name`, if there is one.
    #[must_use]
    pub fn from_name(name: &FunctionName) -> Option<Self> {
        UnaryOperator::from_name(name)
            .map(Self::Unary)
            .or_else(|| BinaryOperator::from_name(name).map(Self::Binary))
    }
}

impl From<UnaryOperator> for Operator {
    fn from(operator: UnaryOperator) -> Self {
        Self::Unary(operator)
    }
}

impl From<BinaryOperator> for Operator {
    fn from(operator: BinaryOperator) -> Self {
        Self::Binary(operator)
    }
}

impl Display for Operator {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(self.name())
    }
}

/// A built-in operation on collections, such as `size` or `append`. Unlike an operator, it works across element
/// types, so each use is instantiated to the ground types of its operands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CollectionOperation {
    List,
    Size,
    Get,
    First,
    Last,
    Append,
    Prepend,
    Concat,
    Insert,
    Remove,
    Contains,
}

impl CollectionOperation {
    /// Every operation on collections.
    pub const ALL: [Self; 11] = [
        Self::List,
        Self::Size,
        Self::Get,
        Self::First,
        Self::Last,
        Self::Append,
        Self::Prepend,
        Self::Concat,
        Self::Insert,
        Self::Remove,
        Self::Contains,
    ];

    /// The name by which source text calls this operation.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Size => "size",
            Self::Get => "get",
            Self::First => "first",
            Self::Last => "last",
            Self::Append => "append",
            Self::Prepend => "prepend",
            Self::Concat => "concat",
            Self::Insert => "insert",
            Self::Remove => "remove",
            Self::Contains => "contains",
        }
    }

    /// The operation that source text calls `name`, if there is one.
    #[must_use]
    pub fn from_name(name: &FunctionName) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|operation: &Self| *name == *operation.name())
    }
}

impl Display for CollectionOperation {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(self.name())
    }
}

/// A built-in function that takes the name of a function as its first argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HigherOrder {
    Map,
    Fold,
}

impl HigherOrder {
    /// Every higher-order function.
    pub const ALL: [Self; 2] = [Self::Map, Self::Fold];

    /// The name by which source text calls this function.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Fold => "fold",
        }
    }

    /// The higher-order function that source text calls `name`, if there is one.
    #[must_use]
    pub fn from_name(name: &FunctionName) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|higher_order: &Self| *name == *higher_order.name())
    }
}

impl Display for HigherOrder {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(self.name())
    }
}

/// Any function that the language provides, as source text names it. Each kind has its own typing rules and its own
/// way of running, so code that handles one kind takes the type of that kind rather than this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Builtin {
    Operator(Operator),
    Collection(CollectionOperation),
    HigherOrder(HigherOrder),
}

impl Builtin {
    /// The built-in function that source text calls `name`, if there is one.
    #[must_use]
    pub fn from_name(name: &FunctionName) -> Option<Self> {
        Operator::from_name(name)
            .map(Self::Operator)
            .or_else(|| CollectionOperation::from_name(name).map(Self::Collection))
            .or_else(|| HigherOrder::from_name(name).map(Self::HigherOrder))
    }

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Operator(operator) => operator.name(),
            Self::Collection(operation) => operation.name(),
            Self::HigherOrder(higher_order) => higher_order.name(),
        }
    }
}

impl From<Operator> for Builtin {
    fn from(operator: Operator) -> Self {
        Self::Operator(operator)
    }
}

impl From<CollectionOperation> for Builtin {
    fn from(operation: CollectionOperation) -> Self {
        Self::Collection(operation)
    }
}

impl From<HigherOrder> for Builtin {
    fn from(higher_order: HigherOrder) -> Self {
        Self::HigherOrder(higher_order)
    }
}

impl Display for Builtin {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::{BinaryOperator, Builtin, CollectionOperation, HigherOrder, Operator, UnaryOperator};
    use crate::child_count::ChildCount;
    use crate::name::FunctionName;

    #[test]
    fn test_operator_arity() {
        assert_eq!(Operator::from(UnaryOperator::Not).arity(), ChildCount::ONE);
        assert_eq!(Operator::from(UnaryOperator::SquareRoot).arity(), ChildCount::ONE);
        assert_eq!(Operator::from(BinaryOperator::Add).arity(), ChildCount::TWO);
        assert_eq!(Operator::from(BinaryOperator::Xor).arity(), ChildCount::TWO);
        assert_eq!(
            Operator::from(BinaryOperator::GreaterThanOrEqual).arity(),
            ChildCount::TWO
        );
    }

    #[test]
    fn test_names_round_trip() {
        let builtins: Vec<Builtin> = UnaryOperator::ALL
            .into_iter()
            .map(Operator::from)
            .chain(BinaryOperator::ALL.into_iter().map(Operator::from))
            .map(Builtin::from)
            .chain(CollectionOperation::ALL.into_iter().map(Builtin::from))
            .chain(HigherOrder::ALL.into_iter().map(Builtin::from))
            .collect();
        assert_eq!(builtins.len(), 29);
        for builtin in builtins {
            assert_eq!(Builtin::from_name(&FunctionName::new(builtin.name())), Some(builtin));
            assert_eq!(builtin.to_string(), builtin.name());
        }
    }

    #[test]
    fn test_every_kind_displays_its_name() {
        assert_eq!(UnaryOperator::Not.to_string(), "not");
        assert_eq!(BinaryOperator::Add.to_string(), "+");
        assert_eq!(Operator::Binary(BinaryOperator::Xor).to_string(), "xor");
        assert_eq!(CollectionOperation::Append.to_string(), "append");
        assert_eq!(HigherOrder::Fold.to_string(), "fold");
    }

    #[test]
    fn test_each_kind_knows_only_its_own_names() {
        assert_eq!(
            Operator::from_name(&FunctionName::new("+")),
            Some(Operator::Binary(BinaryOperator::Add))
        );
        assert_eq!(
            Operator::from_name(&FunctionName::new("not")),
            Some(Operator::Unary(UnaryOperator::Not))
        );
        assert_eq!(UnaryOperator::from_name(&FunctionName::new("+")), None);
        assert_eq!(BinaryOperator::from_name(&FunctionName::new("not")), None);
        assert_eq!(Operator::from_name(&FunctionName::new("size")), None);
        assert_eq!(
            CollectionOperation::from_name(&FunctionName::new("size")),
            Some(CollectionOperation::Size)
        );
        assert_eq!(CollectionOperation::from_name(&FunctionName::new("map")), None);
        assert_eq!(
            HigherOrder::from_name(&FunctionName::new("fold")),
            Some(HigherOrder::Fold)
        );
        assert_eq!(HigherOrder::from_name(&FunctionName::new("+")), None);
    }

    #[test]
    fn test_unknown_names() {
        for name in ["main", "square", "<>", "", "Add"] {
            assert_eq!(Builtin::from_name(&FunctionName::new(name)), None, "{name}");
        }
    }
}

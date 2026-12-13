//! The untyped syntax tree. Names are unresolved and no node has a type yet.

use crate::error::ParseErrorKind;
use crate::span::Spanned;
use crate::symbol::Symbol;
use carbide_ast::FunctionName;
use carbide_ast::LiteralValue;
use carbide_ast::VariableName;
use carbide_types::EnumName;
use carbide_types::FieldName;
use carbide_types::NewTypeName;
use carbide_types::StructName;
use carbide_types::VariantName;
use smol_str::SmolStr;
use std::fmt::Display;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;

/// Everything defined by one source text, in source order.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct SyntaxTree {
    definitions: Vec<Spanned<Definition>>,
}

impl SyntaxTree {
    pub(crate) const fn new(definitions: Vec<Spanned<Definition>>) -> Self {
        Self { definitions }
    }

    #[must_use]
    pub fn definitions(&self) -> &[Spanned<Definition>] {
        &self.definitions
    }
}

/// The name of a type as written in a type position: capitalized and unqualified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeName(Symbol);

impl TypeName {
    pub(crate) fn new(symbol: Symbol) -> Result<Self, ParseErrorKind> {
        if symbol.is_qualified() {
            Err(ParseErrorKind::QualifiedName(symbol))
        } else if symbol.is_capitalized() {
            Ok(Self(symbol))
        } else {
            Err(ParseErrorKind::NotCapitalized(symbol))
        }
    }

    /// Turns this name into the name of a type that it declares.
    pub(crate) fn into_name<Name: From<SmolStr>>(self) -> Name {
        self.0.into_name()
    }

    #[cfg(test)]
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl Display for TypeName {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        self.0.fmt(formatter)
    }
}

/// The name of a struct, new-type, or enum variant as written where a value is built or matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstructorName {
    /// A struct or new-type, such as `Point`.
    Type(TypeName),
    /// An enum variant, which is always qualified by its enum, such as `Shape::Circle`.
    Variant {
        enum_name: TypeName,
        variant_name: VariantName,
    },
}

impl ConstructorName {
    /// Gives the symbol back if it is not capitalized.
    pub(crate) fn new(symbol: Symbol) -> Result<Self, Symbol> {
        if !symbol.is_capitalized() {
            return Err(symbol);
        }
        Ok(match symbol.split_qualified() {
            Some((enum_symbol, variant_symbol)) => Self::Variant {
                enum_name: TypeName(enum_symbol),
                variant_name: variant_symbol.into_name(),
            },
            None => Self::Type(TypeName(symbol)),
        })
    }
}

impl PartialEq<str> for TypeName {
    fn eq(&self, other: &str) -> bool {
        self.0.is_written_as(other)
    }
}

impl Display for ConstructorName {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::Type(name) => name.fmt(formatter),
            Self::Variant {
                enum_name,
                variant_name,
            } => write!(formatter, "{enum_name}::{variant_name}"),
        }
    }
}

/// A mention of a type, as written in a field, payload, parameter, or return position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeReference {
    /// `()`
    Unit,
    Named(TypeName),
    /// A type constructor applied to types, such as `(List Float64)`. There is at least one argument.
    Applied {
        constructor: TypeName,
        arguments: Vec<Spanned<TypeReference>>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Definition {
    NewType(NewTypeDeclaration),
    Struct(StructDeclaration),
    Enum(EnumDeclaration),
    Function(FunctionDeclaration),
    HostFunction(HostFunctionDeclaration),
}

/// A new type that wraps an existing type.
#[derive(Debug, Clone, PartialEq)]
pub struct NewTypeDeclaration {
    name: Spanned<NewTypeName>,
    wrapped_type: Spanned<TypeReference>,
}

impl NewTypeDeclaration {
    pub(crate) const fn new(name: Spanned<NewTypeName>, wrapped_type: Spanned<TypeReference>) -> Self {
        Self { name, wrapped_type }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<NewTypeName> {
        &self.name
    }

    #[must_use]
    pub const fn wrapped_type(&self) -> &Spanned<TypeReference> {
        &self.wrapped_type
    }
}

/// A named type with named fields.
#[derive(Debug, Clone, PartialEq)]
pub struct StructDeclaration {
    name: Spanned<StructName>,
    fields: Vec<FieldDeclaration>,
}

impl StructDeclaration {
    pub(crate) const fn new(name: Spanned<StructName>, fields: Vec<FieldDeclaration>) -> Self {
        Self { name, fields }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<StructName> {
        &self.name
    }

    #[must_use]
    pub fn fields(&self) -> &[FieldDeclaration] {
        &self.fields
    }
}

/// A field of a struct, with its type.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldDeclaration {
    name: Spanned<FieldName>,
    declared_type: Spanned<TypeReference>,
}

impl FieldDeclaration {
    pub(crate) const fn new(name: Spanned<FieldName>, declared_type: Spanned<TypeReference>) -> Self {
        Self { name, declared_type }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<FieldName> {
        &self.name
    }

    #[must_use]
    pub const fn declared_type(&self) -> &Spanned<TypeReference> {
        &self.declared_type
    }
}

/// A named type that is one of several variants.
#[derive(Debug, Clone, PartialEq)]
pub struct EnumDeclaration {
    name: Spanned<EnumName>,
    variants: Vec<VariantDeclaration>,
}

impl EnumDeclaration {
    pub(crate) const fn new(name: Spanned<EnumName>, variants: Vec<VariantDeclaration>) -> Self {
        Self { name, variants }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<EnumName> {
        &self.name
    }

    #[must_use]
    pub fn variants(&self) -> &[VariantDeclaration] {
        &self.variants
    }
}

/// A variant of an enum, with the types of its payload.
#[derive(Debug, Clone, PartialEq)]
pub struct VariantDeclaration {
    name: Spanned<VariantName>,
    payload_types: Vec<Spanned<TypeReference>>,
}

impl VariantDeclaration {
    pub(crate) const fn new(name: Spanned<VariantName>, payload_types: Vec<Spanned<TypeReference>>) -> Self {
        Self { name, payload_types }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<VariantName> {
        &self.name
    }

    #[must_use]
    pub fn payload_types(&self) -> &[Spanned<TypeReference>] {
        &self.payload_types
    }
}

/// A named function with typed parameters, a return type and a body.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionDeclaration {
    name: Spanned<FunctionName>,
    parameters: Vec<Parameter>,
    return_type: Spanned<TypeReference>,
    body: Expression,
}

impl FunctionDeclaration {
    pub(crate) const fn new(
        name: Spanned<FunctionName>,
        parameters: Vec<Parameter>,
        return_type: Spanned<TypeReference>,
        body: Expression,
    ) -> Self {
        Self {
            name,
            parameters,
            return_type,
            body,
        }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<FunctionName> {
        &self.name
    }

    #[must_use]
    pub fn parameters(&self) -> &[Parameter] {
        &self.parameters
    }

    #[must_use]
    pub const fn return_type(&self) -> &Spanned<TypeReference> {
        &self.return_type
    }

    #[must_use]
    pub const fn body(&self) -> &Expression {
        &self.body
    }
}

/// A function that the embedding host implements: its signature, without a body.
#[derive(Debug, Clone, PartialEq)]
pub struct HostFunctionDeclaration {
    name: Spanned<FunctionName>,
    parameters: Vec<Parameter>,
    return_type: Spanned<TypeReference>,
}

impl HostFunctionDeclaration {
    pub(crate) const fn new(
        name: Spanned<FunctionName>,
        parameters: Vec<Parameter>,
        return_type: Spanned<TypeReference>,
    ) -> Self {
        Self {
            name,
            parameters,
            return_type,
        }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<FunctionName> {
        &self.name
    }

    #[must_use]
    pub fn parameters(&self) -> &[Parameter] {
        &self.parameters
    }

    #[must_use]
    pub const fn return_type(&self) -> &Spanned<TypeReference> {
        &self.return_type
    }
}

/// A parameter of a function, with its type.
#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    name: Spanned<VariableName>,
    declared_type: Spanned<TypeReference>,
}

impl Parameter {
    pub(crate) const fn new(name: Spanned<VariableName>, declared_type: Spanned<TypeReference>) -> Self {
        Self { name, declared_type }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<VariableName> {
        &self.name
    }

    #[must_use]
    pub const fn declared_type(&self) -> &Spanned<TypeReference> {
        &self.declared_type
    }
}

pub type Expression = Spanned<ExpressionKind>;

#[derive(Debug, Clone, PartialEq)]
pub enum ExpressionKind {
    Literal(LiteralValue),
    Variable(VariableName),
    /// `instance.field`. Longer chains nest to the left, so `a.b.c` accesses `c` of `a.b`.
    FieldAccess {
        instance: Box<Expression>,
        field: Spanned<FieldName>,
    },
    /// A call of a function or operator.
    Call {
        function: Spanned<FunctionName>,
        arguments: Vec<Expression>,
    },
    /// `(empty Type)`: the empty list, map, or set of that type.
    Empty {
        collection_type: Spanned<TypeReference>,
    },
    /// `(Option::None Type)`: the absent value of the option type whose elements have that type.
    EmptyOption {
        element_type: Spanned<TypeReference>,
    },
    /// A struct or enum value, built by its constructor.
    Construct {
        constructor: Spanned<ConstructorName>,
        arguments: Vec<Expression>,
    },
    /// Bindings of names to values, in scope in the body.
    Let {
        bindings: Vec<LetBinding>,
        body: Box<Expression>,
    },
    /// Evaluates the consequent or the alternative, depending on the condition.
    If {
        condition: Box<Expression>,
        consequent: Box<Expression>,
        alternative: Box<Expression>,
    },
    /// Evaluates the body of the first arm whose pattern matches the scrutinee.
    Match {
        scrutinee: Box<Expression>,
        arms: Vec<MatchArm>,
    },
}

/// A name bound to a value.
#[derive(Debug, Clone, PartialEq)]
pub struct LetBinding {
    name: Spanned<VariableName>,
    value: Expression,
}

impl LetBinding {
    pub(crate) const fn new(name: Spanned<VariableName>, value: Expression) -> Self {
        Self { name, value }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<VariableName> {
        &self.name
    }

    #[must_use]
    pub const fn value(&self) -> &Expression {
        &self.value
    }
}

/// A pattern and the body to evaluate when it matches.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    pattern: Pattern,
    body: Expression,
}

impl MatchArm {
    pub(crate) const fn new(pattern: Pattern, body: Expression) -> Self {
        Self { pattern, body }
    }

    #[must_use]
    pub const fn pattern(&self) -> &Pattern {
        &self.pattern
    }

    #[must_use]
    pub const fn body(&self) -> &Expression {
        &self.body
    }
}

pub type Pattern = Spanned<PatternKind>;

#[derive(Debug, Clone, PartialEq)]
pub enum PatternKind {
    Binding(VariableName),
    /// `(constructor field...)`
    Constructor {
        constructor: Spanned<ConstructorName>,
        fields: Vec<Pattern>,
    },
}

#[cfg(test)]
mod tests {
    use super::ConstructorName;
    use super::TypeName;
    use crate::error::ParseErrorKind;
    use crate::symbol::Symbol;
    use carbide_types::VariantName;

    fn symbol(text: &str) -> Symbol {
        Symbol::new(text).unwrap()
    }

    #[test]
    fn test_type_names() {
        let name: TypeName = TypeName::new(symbol("Int32")).unwrap();
        assert_eq!(name.as_str(), "Int32");
        assert_eq!(name.to_string(), "Int32");
        assert_eq!(
            TypeName::new(symbol("int32")),
            Err(ParseErrorKind::NotCapitalized(symbol("int32")))
        );
        assert_eq!(
            TypeName::new(symbol("Shape::Circle")),
            Err(ParseErrorKind::QualifiedName(symbol("Shape::Circle")))
        );
    }

    #[test]
    fn test_constructor_names() {
        for text in ["Circle", "Shape::Circle"] {
            let name: ConstructorName = ConstructorName::new(symbol(text)).unwrap();
            assert_eq!(name.to_string(), text);
        }
        assert_eq!(
            ConstructorName::new(symbol("Circle")),
            Ok(ConstructorName::Type(TypeName::new(symbol("Circle")).unwrap()))
        );
        assert_eq!(
            ConstructorName::new(symbol("Shape::Circle")),
            Ok(ConstructorName::Variant {
                enum_name: TypeName::new(symbol("Shape")).unwrap(),
                variant_name: VariantName::new("Circle"),
            })
        );
        assert_eq!(ConstructorName::new(symbol("circle")), Err(symbol("circle")));
    }
}

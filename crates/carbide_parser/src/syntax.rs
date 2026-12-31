//! The untyped syntax tree. Names are unresolved and no node has a type yet.

use crate::span::Spanned;
use crate::symbol::QUALIFIER_SEPARATOR;
use crate::tree::SpannedNode;
use crate::tree::SpannedTree;
use carbide_ast::VariableName;
use carbide_types::CollectionFunction;
use carbide_types::FieldName;
use carbide_types::FoldKind;
use carbide_types::FunctionName;
use carbide_types::NewTypeName;
use carbide_types::StructName;
use carbide_types::TypeName;
use carbide_types::VariantName;
use carbide_types::{EnumName, LiteralValue, OptionVariant, TypeConstructor};
use std::fmt::Display;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;

/// A type as written, such as `Point` or `(Map String (List Int32))`, stored flat like an `Expression`. Each node
/// names a type or a type constructor, and its children are the types that the constructor is applied to.
pub type TypeExpression = SpannedTree<TypeName>;

/// A node of a `TypeExpression`.
pub type TypeExpressionNode<'tree> = SpannedNode<'tree, TypeName>;

/// Everything defined by one source text, in source order.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct DefinitionTree {
    definitions: Vec<Spanned<Definition>>,
}

impl DefinitionTree {
    pub(crate) const fn new(definitions: Vec<Spanned<Definition>>) -> Self {
        Self { definitions }
    }

    #[must_use]
    pub fn definitions(&self) -> &[Spanned<Definition>] {
        &self.definitions
    }
}

/// An enum variant, which is always qualified by its enum.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct QualifiedVariant {
    enum_name: EnumName,
    variant_name: VariantName,
}

impl QualifiedVariant {
    #[must_use]
    pub const fn new(enum_name: EnumName, variant_name: VariantName) -> Self {
        Self {
            enum_name,
            variant_name,
        }
    }

    #[must_use]
    pub const fn enum_name(&self) -> &EnumName {
        &self.enum_name
    }

    #[must_use]
    pub const fn variant_name(&self) -> &VariantName {
        &self.variant_name
    }
}

impl Display for QualifiedVariant {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        write!(
            formatter,
            "{}{QUALIFIER_SEPARATOR}{}",
            self.enum_name, self.variant_name
        )
    }
}

/// The name of a function as written where it is called, or where it is given to `List::map` or a `fold`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CalleeName {
    /// A function of the program, or a built-in one whose name is not qualified, such as `+`.
    Unqualified(FunctionName),
    /// A built-in function on collections, such as `List::size`.
    Collection(CollectionFunction),
}

impl Display for CalleeName {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::Unqualified(name) => name.fmt(formatter),
            Self::Collection(function) => function.fmt(formatter),
        }
    }
}

/// The name of a struct, new-type, or enum variant as written where a value is built or matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstructorName {
    /// A struct or new-type, such as `Point`.
    Type(TypeName),
    /// An enum variant, such as `Shape::Circle`.
    Variant(QualifiedVariant),
}

impl ConstructorName {
    /// Which variant of the built-in `Option` this names, if it names one.
    #[must_use]
    pub fn option_variant(&self) -> Option<OptionVariant> {
        let Self::Variant(variant): &Self = self else {
            return None;
        };
        let enum_name: TypeName = TypeName::from(variant.enum_name());
        if TypeConstructor::from_name(&enum_name) != Some(TypeConstructor::Option) {
            return None;
        }
        OptionVariant::from_name(&variant.variant_name().to_string())
    }
}

impl Display for ConstructorName {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::Type(name) => name.fmt(formatter),
            Self::Variant(variant) => variant.fmt(formatter),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Definition {
    NewType(NewTypeDeclaration),
    Struct(StructDeclaration),
    Enum(EnumDeclaration),
    Function(FunctionDeclaration),
}

/// A new type that wraps an existing type.
#[derive(Debug, Clone, PartialEq)]
pub struct NewTypeDeclaration {
    name: Spanned<NewTypeName>,
    wrapped_type: TypeExpression,
}

impl NewTypeDeclaration {
    pub(crate) const fn new(name: Spanned<NewTypeName>, wrapped_type: TypeExpression) -> Self {
        Self { name, wrapped_type }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<NewTypeName> {
        &self.name
    }

    #[must_use]
    pub const fn wrapped_type(&self) -> &TypeExpression {
        &self.wrapped_type
    }
}

/// A named type with named fields.
#[derive(Debug, Clone, PartialEq)]
pub struct StructDeclaration {
    name: Spanned<StructName>,
    fields: Vec<Spanned<FieldDeclaration>>,
}

impl StructDeclaration {
    pub(crate) const fn new(name: Spanned<StructName>, fields: Vec<Spanned<FieldDeclaration>>) -> Self {
        Self { name, fields }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<StructName> {
        &self.name
    }

    #[must_use]
    pub fn fields(&self) -> &[Spanned<FieldDeclaration>] {
        &self.fields
    }
}

/// A field of a struct, with its type.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldDeclaration {
    name: Spanned<FieldName>,
    declared_type: TypeExpression,
}

impl FieldDeclaration {
    pub(crate) const fn new(name: Spanned<FieldName>, declared_type: TypeExpression) -> Self {
        Self { name, declared_type }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<FieldName> {
        &self.name
    }

    #[must_use]
    pub const fn declared_type(&self) -> &TypeExpression {
        &self.declared_type
    }
}

/// A named type that is one of several variants.
#[derive(Debug, Clone, PartialEq)]
pub struct EnumDeclaration {
    name: Spanned<EnumName>,
    variants: Vec<Spanned<VariantDeclaration>>,
}

impl EnumDeclaration {
    pub(crate) const fn new(name: Spanned<EnumName>, variants: Vec<Spanned<VariantDeclaration>>) -> Self {
        Self { name, variants }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<EnumName> {
        &self.name
    }

    #[must_use]
    pub fn variants(&self) -> &[Spanned<VariantDeclaration>] {
        &self.variants
    }
}

/// A variant of an enum, with the types of its payload.
#[derive(Debug, Clone, PartialEq)]
pub struct VariantDeclaration {
    name: Spanned<VariantName>,
    payload_types: Vec<TypeExpression>,
}

impl VariantDeclaration {
    pub(crate) const fn new(name: Spanned<VariantName>, payload_types: Vec<TypeExpression>) -> Self {
        Self { name, payload_types }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<VariantName> {
        &self.name
    }

    #[must_use]
    pub fn payload_types(&self) -> &[TypeExpression] {
        &self.payload_types
    }
}

/// A named function with typed parameters, a return type and a body.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionDeclaration {
    name: Spanned<FunctionName>,
    parameters: Vec<Spanned<Parameter>>,
    return_type: TypeExpression,
    body: Expression,
}

impl FunctionDeclaration {
    pub(crate) const fn new(
        name: Spanned<FunctionName>,
        parameters: Vec<Spanned<Parameter>>,
        return_type: TypeExpression,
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
    pub fn parameters(&self) -> &[Spanned<Parameter>] {
        &self.parameters
    }

    #[must_use]
    pub const fn return_type(&self) -> &TypeExpression {
        &self.return_type
    }

    #[must_use]
    pub const fn body(&self) -> &Expression {
        &self.body
    }
}

/// A parameter of a function, with its type.
#[derive(Debug, Clone, PartialEq)]
pub struct Parameter {
    name: Spanned<VariableName>,
    declared_type: TypeExpression,
}

impl Parameter {
    pub(crate) const fn new(name: Spanned<VariableName>, declared_type: TypeExpression) -> Self {
        Self { name, declared_type }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<VariableName> {
        &self.name
    }

    #[must_use]
    pub const fn declared_type(&self) -> &TypeExpression {
        &self.declared_type
    }
}

/// An expression, stored flat so that it can nest without limit. Which children a node has depends on its kind.
pub type Expression = SpannedTree<ExpressionKind>;

/// A node of an `Expression`.
pub type ExpressionNode<'tree> = SpannedNode<'tree, ExpressionKind>;

#[derive(Debug, Clone, PartialEq)]
pub enum ExpressionKind {
    Literal(LiteralValue),
    Variable(VariableName),
    /// `instance.field`. The instance is the only child. Longer chains nest to the left, so `a.b.c`
    /// accesses `c` of `a.b`.
    FieldAccess {
        field: Spanned<FieldName>,
    },
    /// A call of a function or operator. The children are the arguments.
    Call {
        function: Spanned<CalleeName>,
    },
    /// A struct, new-type, or enum value, built by its constructor. The children are the arguments.
    Construct {
        constructor: Spanned<ConstructorName>,
    },
    /// Bindings of names to values, in scope in the body. The children are one value for each binding, in
    /// order, and then the body.
    Let {
        bindings: Vec<Spanned<LetBinding>>,
    },
    /// Evaluates the consequent or the alternative, depending on the condition. The children are the
    /// condition, the consequent, and the alternative.
    If,
    /// Evaluates the body of the first arm whose pattern matches the scrutinee. The children are the
    /// scrutinee and then the body of each arm, in the order of the arms.
    Match {
        arms: Vec<Spanned<MatchArm>>,
    },
    /// `(list element...)`. The children are the elements, of which there is at least one.
    List,
    /// `(empty Type)`, the empty collection of that type.
    Empty {
        collection_type: TypeExpression,
    },
    /// `(Option::Some value)`. The value is the only child.
    OptionSome,
    /// `(Option::None Type)`, the absent value of the `Option` type with that element type.
    OptionNone {
        element_type: TypeExpression,
    },
    /// `(List::map function list)`. The list is the only child.
    Map {
        function: Spanned<CalleeName>,
    },
    /// `(List::fold function initial collection)`, and likewise for a `Set` or `Map`. The children are the initial
    /// value and the collection.
    Fold {
        kind: FoldKind,
        function: Spanned<CalleeName>,
    },
}

/// A `(name value)` binding of a `let`. The value is a child of the `let` node.
#[derive(Debug, Clone, PartialEq)]
pub struct LetBinding {
    name: Spanned<VariableName>,
}

impl LetBinding {
    pub(crate) const fn new(name: Spanned<VariableName>) -> Self {
        Self { name }
    }

    #[must_use]
    pub const fn name(&self) -> &Spanned<VariableName> {
        &self.name
    }
}

/// A `(pattern body)` arm of a `match`. The body is a child of the `match` node.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm {
    pattern: Pattern,
}

impl MatchArm {
    pub(crate) const fn new(pattern: Pattern) -> Self {
        Self { pattern }
    }

    #[must_use]
    pub const fn pattern(&self) -> &Pattern {
        &self.pattern
    }
}

/// A pattern, stored flat like an `Expression`.
pub type Pattern = SpannedTree<PatternKind>;

/// A node of a `Pattern`.
pub type PatternNode<'tree> = SpannedNode<'tree, PatternKind>;

#[derive(Debug, Clone, PartialEq)]
pub enum PatternKind {
    Binding(VariableName),
    /// `(constructor field...)`. The children are the patterns of the fields.
    Constructor {
        constructor: Spanned<ConstructorName>,
    },
}

#[cfg(test)]
mod tests {
    use super::QualifiedVariant;
    use carbide_types::EnumName;
    use carbide_types::VariantName;

    #[test]
    fn test_parts_of_a_qualified_variant() {
        let variant: QualifiedVariant =
            QualifiedVariant::new(EnumName::new("Shape").unwrap(), VariantName::new("Circle").unwrap());
        assert_eq!(variant.enum_name(), &EnumName::new("Shape").unwrap());
        assert_eq!(variant.variant_name(), &VariantName::new("Circle").unwrap());
        assert_eq!(variant.to_string(), "Shape::Circle");
    }
}

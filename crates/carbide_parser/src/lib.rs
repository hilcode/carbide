//! Turns Carbide source text into an untyped syntax tree.
//!
//! Parsing happens in three stages: the lexer splits text into tokens, the form reader
//! nests those tokens into S-expressions, and the parser interprets each S-expression as a
//! definition, expression, or pattern. Names are not resolved and types are not checked here.
//!
//! Nothing in the crate recurses once per level of nesting: forms, expressions, and patterns are stored
//! flat in post-order, and the stages that build them keep their own stack of pending work. Source text
//! therefore nests as deeply as memory allows.

mod error;
mod form;
mod lexer;
mod literal;
mod parser;
mod span;
mod symbol;
mod syntax;
mod tree;

pub use carbide_ast::{FunctionName, LiteralValue, VariableName};
pub use carbide_tree::NodeLimit;
pub use carbide_types::{
    EnumName, FieldName, NameError, NewTypeName, PrimitiveType, StructName, TypeId, TypeName, VariantName,
};
pub use error::{ExpectedForm, FormDescription, FormUsage, ParseError, ParseErrorKind};
pub use span::{SourcePosition, Span, Spanned};
pub use syntax::{
    ConstructorName, Definition, DefinitionTree, EnumDeclaration, Expression, ExpressionKind, ExpressionNode,
    FieldDeclaration, FunctionDeclaration, LetBinding, MatchArm, NewTypeDeclaration, Parameter, Pattern, PatternKind,
    PatternNode, QualifiedVariant, StructDeclaration, VariantDeclaration,
};
pub use tree::{SpannedTree, SyntaxNode};

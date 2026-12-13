//! Turns Carbide source text into an untyped syntax tree.
//!
//! Parsing happens in three stages: the lexer splits text into tokens, the form reader
//! nests those tokens into S-expressions, and the parser interprets each S-expression as a
//! definition, expression, or pattern. Names are not resolved and types are not checked here.

mod error;
mod form;
mod lexer;
mod literal;
mod nesting_limit;
mod parser;
mod span;
mod symbol;
mod syntax;

pub use error::{FormDescription, ParseError, ParseErrorKind};
pub use nesting_limit::NestingLimit;
pub use span::{SourcePosition, Span, Spanned};
pub use symbol::{Keyword, Symbol};
pub use syntax::{
    ConstructorName, Definition, EnumDeclaration, Expression, ExpressionKind, FieldDeclaration, FunctionDeclaration,
    HostFunctionDeclaration, LetBinding, MatchArm, NewTypeDeclaration, Parameter, Pattern, PatternKind,
    StructDeclaration, SyntaxTree, TypeName, TypeReference, VariantDeclaration,
};

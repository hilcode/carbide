//! The types of a program, and what the front end and the VM both have to know about its values and built-in
//! functions. Each type has a `TypeId`, handed out by the program's one `TypeRegistry`, and every name is validated
//! when it is made.

mod arity;
mod builtin;
mod collection;
mod error;
mod keyword;
mod kind;
mod literal;
mod name;
mod operand_rule;
mod part_list;
mod registry;
mod source_map;
mod span;
mod spelling;
mod type_id;
mod unprintable;
mod word;

pub use arity::Arity;
pub use builtin::Builtin;
pub use collection::{CollectionFunction, FoldKind, OptionVariant, SpecialForm, TypeConstructor};
pub use error::{NameError, TypeError};
pub use keyword::Keyword;
pub use kind::{
    EnumDef, EnumDefBuilder, FieldDef, FieldIndex, NewTypeDef, PartIndex, PrimitiveType, StructDef, StructDefBuilder,
    TypeKind, VacantField, VacantVariant, VariantDef, VariantIndex, VariantRefusal,
};
pub use literal::LiteralValue;
pub use name::{EnumName, FieldName, FunctionName, NameRule, NewTypeName, StructName, TypeName, VariantName};
pub use operand_rule::OperandRule;
pub use part_list::{PartList, VacantPart};
pub use registry::TypeRegistry;
pub use source_map::{NodeLocation, SourceMap};
pub use span::{SourcePosition, Span, LINE_BREAK};
pub use spelling::TypeSpelling;
pub use type_id::TypeId;
pub use unprintable::ShownCharacter;
pub use word::SourceWord;

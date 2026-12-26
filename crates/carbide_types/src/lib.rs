//! The types of a program. Each has a `TypeId`, handed out by the program's one `TypeRegistry`, and every name
//! is validated when it is made.

mod error;
mod keyword;
mod kind;
mod name;
mod part_list;
mod registry;
mod type_id;
mod word;

pub use error::{NameError, TypeError};
pub use keyword::Keyword;
pub use kind::{
    EnumDef, EnumDefBuilder, FieldDef, FieldIndex, NewTypeDef, PrimitiveType, StructDef, StructDefBuilder, TypeKind,
    VacantField, VacantVariant, VariantDef, VariantIndex,
};
pub use name::{EnumName, FieldName, NameRule, NewTypeName, StructName, TypeName, VariantName};
pub use part_list::{PartList, VacantPart};
pub use registry::TypeRegistry;
pub use type_id::TypeId;
pub use word::SourceWord;

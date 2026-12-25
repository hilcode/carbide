//! The types of a program. Each has a `TypeId`, handed out by the program's one `TypeRegistry`, and every name
//! is validated when it is made.

mod error;
mod kind;
mod name;
mod registry;
mod type_id;

pub use error::{NameError, TypeError};
pub use kind::{EnumDef, FieldDef, NewTypeDef, PrimitiveType, StructDef, TypeKind, VariantDef};
pub use name::{EnumName, FieldName, NameRule, NewTypeName, SmolStr, StructName, TypeName, VariantName};
pub use registry::TypeRegistry;
pub use type_id::TypeId;

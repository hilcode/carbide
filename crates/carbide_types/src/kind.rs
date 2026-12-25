use crate::error::TypeError;
use crate::name::{EnumName, FieldName, NewTypeName, StructName, VariantName};
use crate::type_id::TypeId;
use std::collections::HashSet;
use std::hash::Hash;

/// Defines `PrimitiveType` and everything else that is fixed per primitive type: its `TypeId` constant, which
/// is its position in this list, and the name that source code uses for it.
macro_rules! define_primitive_types {
    ($($variant:ident => $constant:ident, $name:literal;)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum PrimitiveType {
            $($variant),+
        }

        impl PrimitiveType {
            pub(crate) const ALL: [Self; [$(Self::$variant),+].len()] = [$(Self::$variant),+];

            #[must_use]
            pub const fn type_id(self) -> TypeId {
                TypeId::new(self as u32)
            }

            /// The name that source code uses for the type.
            #[must_use]
            pub(crate) const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name),+
                }
            }
        }

        impl TypeId {
            $(pub const $constant: Self = PrimitiveType::$variant.type_id();)+
        }
    };
}

define_primitive_types! {
    Void => VOID, "Void";
    Bool => BOOL, "Bool";
    I8 => I8, "Int8";
    I16 => I16, "Int16";
    I32 => I32, "Int32";
    I64 => I64, "Int64";
    I128 => I128, "Int128";
    U8 => U8, "Word8";
    U16 => U16, "Word16";
    U32 => U32, "Word32";
    U64 => U64, "Word64";
    U128 => U128, "Word128";
    F32 => F32, "Float32";
    F64 => F64, "Float64";
    Char => CHAR, "Char";
    String => STRING, "String";
}

/// Questions about the names that one definition gives to its parts.
struct PartNames;

impl PartNames {
    /// The first name that occurs a second time, if any does.
    #[must_use]
    fn first_duplicate<'name, Name: Eq + Hash>(names: impl IntoIterator<Item = &'name Name>) -> Option<&'name Name> {
        let mut seen: HashSet<&Name> = HashSet::new();
        names.into_iter().find(|&name| !seen.insert(name))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FieldDef {
    name: FieldName,
    type_id: TypeId,
}

impl FieldDef {
    #[must_use]
    pub const fn new(name: FieldName, type_id: TypeId) -> Self {
        Self { name, type_id }
    }

    #[must_use]
    pub const fn name(&self) -> &FieldName {
        &self.name
    }

    #[must_use]
    pub const fn type_id(&self) -> TypeId {
        self.type_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StructDef {
    name: StructName,
    fields: Vec<FieldDef>,
}

impl StructDef {
    /// # Errors
    ///
    /// If two fields have the same name.
    pub fn new(name: StructName, fields: Vec<FieldDef>) -> Result<Self, TypeError> {
        match PartNames::first_duplicate(fields.iter().map(FieldDef::name)).cloned() {
            Some(field_name) => Err(TypeError::DuplicateFieldName {
                struct_name: name,
                field_name,
            }),
            None => Ok(Self { name, fields }),
        }
    }

    #[must_use]
    pub const fn name(&self) -> &StructName {
        &self.name
    }

    #[must_use]
    pub const fn fields(&self) -> &[FieldDef] {
        self.fields.as_slice()
    }
}

/// A distinct type with the same representation as the type it wraps.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NewTypeDef {
    name: NewTypeName,
    wrapped_type_id: TypeId,
}

impl NewTypeDef {
    #[must_use]
    pub const fn new(name: NewTypeName, wrapped_type_id: TypeId) -> Self {
        Self { name, wrapped_type_id }
    }

    #[must_use]
    pub const fn name(&self) -> &NewTypeName {
        &self.name
    }

    #[must_use]
    pub const fn wrapped_type_id(&self) -> TypeId {
        self.wrapped_type_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VariantDef {
    name: VariantName,
    payload_types: Vec<TypeId>,
}

impl VariantDef {
    #[must_use]
    pub const fn new(name: VariantName, payload_types: Vec<TypeId>) -> Self {
        Self { name, payload_types }
    }

    #[must_use]
    pub const fn name(&self) -> &VariantName {
        &self.name
    }

    #[must_use]
    pub const fn payload_types(&self) -> &[TypeId] {
        self.payload_types.as_slice()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EnumDef {
    name: EnumName,
    variants: Vec<VariantDef>,
}

impl EnumDef {
    /// # Errors
    ///
    /// If there are no variants, or if two variants have the same name.
    pub fn new(name: EnumName, variants: Vec<VariantDef>) -> Result<Self, TypeError> {
        if variants.is_empty() {
            return Err(TypeError::NoVariants(name));
        }
        match PartNames::first_duplicate(variants.iter().map(VariantDef::name)).cloned() {
            Some(variant_name) => Err(TypeError::DuplicateVariantName {
                enum_name: name,
                variant_name,
            }),
            None => Ok(Self { name, variants }),
        }
    }

    #[must_use]
    pub const fn name(&self) -> &EnumName {
        &self.name
    }

    #[must_use]
    pub const fn variants(&self) -> &[VariantDef] {
        self.variants.as_slice()
    }
}

/// A type, with the `TypeId`s of the types that it is made of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeKind {
    Primitive(PrimitiveType),
    NewType(NewTypeDef),
    Struct(StructDef),
    Enum(EnumDef),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_primitive_types_are_numbered_in_order_with_distinct_names() {
        for (position, primitive_type) in PrimitiveType::ALL.iter().enumerate() {
            assert_eq!(primitive_type.type_id(), TypeId::new(u32::try_from(position).unwrap()));
        }
        assert_eq!(PrimitiveType::F64.type_id(), TypeId::F64);
        assert_eq!(PrimitiveType::String.type_id(), TypeId::STRING);
        let names: HashSet<&str> = PrimitiveType::ALL
            .iter()
            .map(|primitive_type| primitive_type.name())
            .collect();
        assert_eq!(names.len(), PrimitiveType::ALL.len());
    }

    #[test]
    fn test_struct_def_cardinality() {
        let zero_field_struct: StructDef = StructDef::new(StructName::new("Empty").unwrap(), Vec::new()).unwrap();
        assert_eq!(zero_field_struct.fields().len(), 0);

        let single_field_struct: StructDef = StructDef::new(
            StructName::new("Label").unwrap(),
            vec![FieldDef::new(FieldName::new("text").unwrap(), TypeId::STRING)],
        )
        .unwrap();
        assert_eq!(single_field_struct.fields().len(), 1);

        let multi_field_struct: StructDef = StructDef::new(
            StructName::new("Point2D").unwrap(),
            vec![
                FieldDef::new(FieldName::new("x").unwrap(), TypeId::F64),
                FieldDef::new(FieldName::new("y").unwrap(), TypeId::F64),
            ],
        )
        .unwrap();
        assert_eq!(multi_field_struct.fields().len(), 2);
    }

    #[test]
    fn test_new_type_def() {
        let definition: NewTypeDef = NewTypeDef::new(NewTypeName::new("Uuid").unwrap(), TypeId::STRING);
        assert_eq!(definition.name(), &NewTypeName::new("Uuid").unwrap());
        assert_eq!(definition.wrapped_type_id(), TypeId::STRING);
    }

    #[test]
    fn test_enum_def_variants() {
        let field: FieldDef = FieldDef::new(FieldName::new("x").unwrap(), TypeId::F64);
        assert_eq!(field.name(), &FieldName::new("x").unwrap());
        assert_eq!(field.type_id(), TypeId::F64);

        let variant: VariantDef = VariantDef::new(VariantName::new("Some").unwrap(), vec![TypeId::F64]);
        assert_eq!(variant.name(), &VariantName::new("Some").unwrap());
        assert_eq!(variant.payload_types(), &[TypeId::F64]);

        let enum_definition: EnumDef = EnumDef::new(
            EnumName::new("OptionFloat").unwrap(),
            vec![VariantDef::new(VariantName::new("None").unwrap(), Vec::new()), variant],
        )
        .unwrap();
        assert_eq!(enum_definition.variants().len(), 2);
    }

    #[test]
    fn test_enum_without_variants_is_rejected() {
        let name: EnumName = EnumName::new("Never").unwrap();
        assert_eq!(EnumDef::new(name.clone(), Vec::new()), Err(TypeError::NoVariants(name)));
    }

    #[test]
    fn test_duplicate_field_and_variant_names_are_rejected() {
        let field: fn(&str) -> FieldDef = |name: &str| FieldDef::new(FieldName::new(name).unwrap(), TypeId::F64);
        assert_eq!(
            StructDef::new(
                StructName::new("Point").unwrap(),
                vec![field("x"), field("y"), field("x")]
            ),
            Err(TypeError::DuplicateFieldName {
                struct_name: StructName::new("Point").unwrap(),
                field_name: FieldName::new("x").unwrap(),
            })
        );

        let variant: fn(&str) -> VariantDef = |name: &str| VariantDef::new(VariantName::new(name).unwrap(), Vec::new());
        assert_eq!(
            EnumDef::new(
                EnumName::new("Color").unwrap(),
                vec![variant("Red"), variant("Green"), variant("Green")]
            ),
            Err(TypeError::DuplicateVariantName {
                enum_name: EnumName::new("Color").unwrap(),
                variant_name: VariantName::new("Green").unwrap(),
            })
        );
    }
}

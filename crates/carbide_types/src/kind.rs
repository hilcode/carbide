use crate::name::{EnumName, FieldName, NewTypeName, StructName, VariantName};
use crate::type_id::TypeId;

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
    Unit => UNIT, "()";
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FieldDef {
    name: FieldName,
    type_id: TypeId,
}

impl FieldDef {
    pub fn new(name: impl Into<FieldName>, type_id: TypeId) -> Self {
        Self {
            name: name.into(),
            type_id,
        }
    }

    #[must_use]
    pub fn name(&self) -> &FieldName {
        &self.name
    }

    #[must_use]
    pub fn type_id(&self) -> TypeId {
        self.type_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StructDef {
    name: StructName,
    fields: Vec<FieldDef>,
}

impl StructDef {
    pub fn new(name: impl Into<StructName>, fields: Vec<FieldDef>) -> Self {
        Self {
            name: name.into(),
            fields,
        }
    }

    #[must_use]
    pub fn name(&self) -> &StructName {
        &self.name
    }

    #[must_use]
    pub fn fields(&self) -> &[FieldDef] {
        &self.fields
    }
}

/// A distinct type with the same representation as the type it wraps.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NewTypeDef {
    name: NewTypeName,
    wrapped_type_id: TypeId,
}

impl NewTypeDef {
    pub fn new(name: impl Into<NewTypeName>, wrapped_type_id: TypeId) -> Self {
        Self {
            name: name.into(),
            wrapped_type_id,
        }
    }

    #[must_use]
    pub fn name(&self) -> &NewTypeName {
        &self.name
    }

    #[must_use]
    pub fn wrapped_type_id(&self) -> TypeId {
        self.wrapped_type_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VariantDef {
    name: VariantName,
    payload_types: Vec<TypeId>,
}

impl VariantDef {
    pub fn new(name: impl Into<VariantName>, payload_types: Vec<TypeId>) -> Self {
        Self {
            name: name.into(),
            payload_types,
        }
    }

    #[must_use]
    pub fn name(&self) -> &VariantName {
        &self.name
    }

    #[must_use]
    pub fn payload_types(&self) -> &[TypeId] {
        &self.payload_types
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EnumDef {
    name: EnumName,
    variants: Vec<VariantDef>,
}

impl EnumDef {
    pub fn new(name: impl Into<EnumName>, variants: Vec<VariantDef>) -> Self {
        Self {
            name: name.into(),
            variants,
        }
    }

    #[must_use]
    pub fn name(&self) -> &EnumName {
        &self.name
    }

    #[must_use]
    pub fn variants(&self) -> &[VariantDef] {
        &self.variants
    }

    #[must_use]
    pub fn variant_index(&self, variant_name: &VariantName) -> Option<VariantIndex> {
        let position: usize = self
            .variants
            .iter()
            .position(|variant| variant.name() == variant_name)?;
        Some(VariantIndex(
            u32::try_from(position).expect("an enum has fewer than 2^32 variants"),
        ))
    }

    /// The variant at `variant_index`, or `None` if the index came from another enum with more variants.
    #[must_use]
    pub fn variant(&self, variant_index: VariantIndex) -> Option<&VariantDef> {
        self.variants.get(variant_index.0 as usize)
    }
}

/// A position in the variants of one `EnumDef`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VariantIndex(u32);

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
    use std::collections::HashSet;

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
        let zero_field_struct: StructDef = StructDef::new("Empty", Vec::new());
        assert_eq!(zero_field_struct.fields().len(), 0);

        let single_field_struct: StructDef = StructDef::new("Label", vec![FieldDef::new("text", TypeId::STRING)]);
        assert_eq!(single_field_struct.fields().len(), 1);

        let multi_field_struct: StructDef = StructDef::new(
            "Point2D",
            vec![FieldDef::new("x", TypeId::F64), FieldDef::new("y", TypeId::F64)],
        );
        assert_eq!(multi_field_struct.fields().len(), 2);
    }

    #[test]
    fn test_new_type_def() {
        let definition: NewTypeDef = NewTypeDef::new("Uuid", TypeId::STRING);
        assert_eq!(definition.name(), &NewTypeName::new("Uuid"));
        assert_eq!(definition.wrapped_type_id(), TypeId::STRING);
    }

    #[test]
    fn test_enum_def_variants() {
        let field: FieldDef = FieldDef::new(FieldName::new("x"), TypeId::F64);
        assert_eq!(field.name(), &FieldName::new("x"));
        assert_eq!(field.type_id(), TypeId::F64);

        let variant: VariantDef = VariantDef::new(VariantName::new("Some"), vec![TypeId::F64]);
        assert_eq!(variant.name(), &VariantName::new("Some"));
        assert_eq!(variant.payload_types(), &[TypeId::F64]);

        let enum_definition: EnumDef = EnumDef::new(
            EnumName::new("OptionFloat"),
            vec![VariantDef::new(VariantName::new("None"), Vec::new()), variant],
        );
        assert_eq!(enum_definition.variants().len(), 2);

        let none_index: VariantIndex = enum_definition.variant_index(&VariantName::new("None")).unwrap();
        let some_index: VariantIndex = enum_definition.variant_index(&VariantName::new("Some")).unwrap();
        assert_ne!(none_index, some_index);
        assert_eq!(
            enum_definition.variant(some_index).unwrap().name(),
            &VariantName::new("Some")
        );
        assert_eq!(enum_definition.variant_index(&VariantName::new("Missing")), None);

        let empty_enum: EnumDef = EnumDef::new(EnumName::new("Never"), Vec::new());
        assert_eq!(empty_enum.variant(some_index), None);
    }
}

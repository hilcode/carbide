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
            /// Every primitive type, in the order of their type identifiers.
            pub const ALL: [Self; [$(Self::$variant),+].len()] = [$(Self::$variant),+];

            #[must_use]
            pub const fn type_id(self) -> TypeId {
                TypeId::new(self as u32)
            }

            /// The name that source code uses for the type.
            #[must_use]
            pub const fn name(self) -> &'static str {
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

impl PrimitiveType {
    /// The primitive type with this identifier, or `None` if it identifies some other type.
    #[must_use]
    pub fn from_type_id(type_id: TypeId) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|primitive_type: &Self| primitive_type.type_id() == type_id)
    }

    /// Whether this is an integer or floating-point type.
    #[must_use]
    pub const fn is_numeric(self) -> bool {
        !matches!(self, Self::Unit | Self::Bool | Self::Char | Self::String)
    }

    /// Whether this is a floating-point type.
    #[must_use]
    pub const fn is_float(self) -> bool {
        matches!(self, Self::F32 | Self::F64)
    }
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

    /// The variants, each with its index.
    pub fn indexed_variants(&self) -> impl Iterator<Item = (VariantIndex, &VariantDef)> {
        self.variants.iter().enumerate().map(|(position, variant)| {
            let variant_index: u16 = u16::try_from(position).expect("an enum has at most `u16::MAX` variants");
            (VariantIndex(variant_index), variant)
        })
    }

    #[must_use]
    pub fn variant_index(&self, variant_name: &VariantName) -> Option<VariantIndex> {
        self.indexed_variants()
            .find(|(_, variant)| variant.name() == variant_name)
            .map(|(variant_index, _)| variant_index)
    }

    /// The variant at `variant_index`, or `None` if the index came from another enum with more variants.
    #[must_use]
    pub fn variant(&self, variant_index: VariantIndex) -> Option<&VariantDef> {
        self.variants.get(variant_index.0 as usize)
    }
}

/// A position in the variants of one `EnumDef`, which has at most `u16::MAX` of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VariantIndex(u16);

impl VariantIndex {
    /// The index of `None` in the values of an `Option` type.
    pub const NONE: Self = Self(0);
    /// The index of `Some` in the values of an `Option` type.
    pub const SOME: Self = Self(1);

    /// Makes an index without an enum to take it from, for tests of code that handles variants.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub const fn for_test(index: u16) -> Self {
        Self(index)
    }
}

/// A type, with the `TypeId`s of the types that it is made of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeKind {
    Primitive(PrimitiveType),
    NewType(NewTypeDef),
    Struct(StructDef),
    Enum(EnumDef),
    List(TypeId),
    Map(TypeId, TypeId),
    Set(TypeId),
    /// A value that is either absent (`None`, variant 0) or present (`Some`, variant 1).
    Option(TypeId),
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
    fn test_primitive_classification() {
        for primitive_type in PrimitiveType::ALL {
            assert_eq!(
                PrimitiveType::from_type_id(primitive_type.type_id()),
                Some(primitive_type)
            );
        }
        assert_eq!(PrimitiveType::from_type_id(TypeId::new(TypeId::FIRST_DYNAMIC)), None);
        let numeric: Vec<PrimitiveType> = PrimitiveType::ALL
            .iter()
            .copied()
            .filter(|primitive_type: &PrimitiveType| primitive_type.is_numeric())
            .collect();
        assert_eq!(numeric.len(), 12);
        assert!(PrimitiveType::F32.is_float() && PrimitiveType::F64.is_float());
        assert!(!PrimitiveType::I32.is_float() && !PrimitiveType::Char.is_float());
    }

    #[test]
    fn test_primitive_names() {
        assert_eq!(PrimitiveType::Unit.name(), "()");
        assert_eq!(PrimitiveType::I32.name(), "Int32");
        assert_eq!(PrimitiveType::U8.name(), "Word8");
        assert_eq!(PrimitiveType::F64.name(), "Float64");
        assert_eq!(PrimitiveType::String.name(), "String");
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
        let indexed: Vec<(VariantIndex, &str)> = enum_definition
            .indexed_variants()
            .map(|(variant_index, variant)| (variant_index, variant.name().as_str()))
            .collect();
        assert_eq!(indexed, vec![(none_index, "None"), (some_index, "Some")]);

        let empty_enum: EnumDef = EnumDef::new(EnumName::new("Never"), Vec::new());
        assert_eq!(empty_enum.variant(some_index), None);
    }
}

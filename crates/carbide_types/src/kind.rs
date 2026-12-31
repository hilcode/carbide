use crate::name::{EnumName, FieldName, NewTypeName, StructName, TypeName, VariantName};
use crate::part_list::{PartList, VacantPart};
use crate::type_id::TypeId;

/// Defines `PrimitiveType` and everything else that is fixed per primitive type: its `TypeId` constant, which
/// is its position in this list, the name that source code uses for it, and the suffix of its number literals.
macro_rules! define_primitive_types {
    ($($variant:ident => $constant:ident, $name:literal, $suffix:expr;)+) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum PrimitiveType {
            $($variant),+
        }

        impl PrimitiveType {
            pub(crate) const ALL: [Self; [$(Self::$variant),+].len()] = [$(Self::$variant),+];

            /// Every primitive type, for tests of crates that depend on this one.
            #[cfg(any(test, feature = "test-support"))]
            pub fn all() -> impl Iterator<Item = Self> {
                Self::ALL.into_iter()
            }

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

            /// What ends a literal of the type, if it is a number type.
            #[must_use]
            pub const fn literal_suffix(self) -> Option<&'static str> {
                match self {
                    $(Self::$variant => $suffix),+
                }
            }
        }

        impl TypeId {
            $(pub const $constant: Self = PrimitiveType::$variant.type_id();)+
        }
    };
}

define_primitive_types! {
    Void => VOID, "Void", None;
    Bool => BOOL, "Bool", None;
    I8 => I8, "Int8", Some("i8");
    I16 => I16, "Int16", Some("i16");
    I32 => I32, "Int32", Some("i32");
    I64 => I64, "Int64", Some("i64");
    I128 => I128, "Int128", Some("i128");
    U8 => U8, "Word8", Some("u8");
    U16 => U16, "Word16", Some("u16");
    U32 => U32, "Word32", Some("u32");
    U64 => U64, "Word64", Some("u64");
    U128 => U128, "Word128", Some("u128");
    F32 => F32, "Float32", Some("f32");
    F64 => F64, "Float64", Some("f64");
    Char => CHAR, "Char", None;
    String => STRING, "String", None;
}

impl PrimitiveType {
    /// The number type whose literals end in `suffix`.
    #[must_use]
    pub fn from_literal_suffix(suffix: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|primitive_type: &Self| primitive_type.literal_suffix() == Some(suffix))
    }

    /// Whether this is an integer or floating-point type.
    #[must_use]
    pub const fn is_numeric(self) -> bool {
        self.literal_suffix().is_some()
    }

    #[must_use]
    pub const fn is_float(self) -> bool {
        matches!(self, Self::F32 | Self::F64)
    }
}

/// Which field of its struct a field is. Only the struct's definition hands them out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FieldIndex(u32);

/// Which variant of its enum a variant is. Only the enum's definition hands them out. It is 16 bits wide so that
/// an instruction of the VM can name a variant and still have room for another operand. Variants are ordered as their
/// enum declares them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VariantIndex(u16);

impl VariantIndex {
    /// The variant of the built-in `Option` that holds no value.
    pub(crate) const NONE: Self = Self(0);

    /// The variant of the built-in `Option` that holds a value.
    pub(crate) const SOME: Self = Self(1);

    /// The most variants that an enum can have: one for each index.
    pub const COUNT: usize = 1 << u16::BITS;

    /// The index of the variant at `position`, without an enum that has one.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub const fn at(position: u16) -> Self {
        Self(position)
    }
}

/// The position of a part of a value: a field of a struct, or a value of the payload of a variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PartIndex(u32);

impl PartIndex {
    /// The positions in order, to pair with the parts of something.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..=u32::MAX).map(Self)
    }

    /// The part of `parts` at this position, if there is one.
    #[must_use]
    pub fn select<Part>(self, parts: &[Part]) -> Option<&Part> {
        parts.get(self.0 as usize)
    }
}

impl From<FieldIndex> for PartIndex {
    fn from(field_index: FieldIndex) -> Self {
        Self(field_index.0)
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
    /// The struct with all of `fields`, for tests, or `None` if two of them have the same name. A
    /// `StructDefBuilder` takes them one at a time.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn new(name: StructName, fields: Vec<FieldDef>) -> Option<Self> {
        let mut builder: StructDefBuilder = StructDefBuilder::new(name);
        for field in fields {
            builder.vacant_field(field.name)?.declare(field.type_id);
        }
        Some(builder.finish())
    }

    #[must_use]
    pub const fn name(&self) -> &StructName {
        &self.name
    }

    #[must_use]
    pub const fn fields(&self) -> &[FieldDef] {
        self.fields.as_slice()
    }

    /// The field called `name`, if there is one, and which field it is.
    #[must_use]
    pub fn field(&self, name: &FieldName) -> Option<(FieldIndex, &FieldDef)> {
        (0..)
            .map(FieldIndex)
            .zip(&self.fields)
            .find(|(_, field): &(FieldIndex, &FieldDef)| field.name() == name)
    }
}

/// Builds a `StructDef` one field at a time.
#[derive(Debug)]
pub struct StructDefBuilder {
    name: StructName,
    fields: PartList<FieldName, FieldDef>,
}

impl StructDefBuilder {
    #[must_use]
    pub fn new(name: StructName) -> Self {
        Self {
            name,
            fields: PartList::default(),
        }
    }

    /// The place for a field called `name`, or `None` if there is a field of that name already.
    pub fn vacant_field(&mut self, name: FieldName) -> Option<VacantField<'_>> {
        self.fields.vacant(name).map(VacantField)
    }

    #[must_use]
    pub fn finish(self) -> StructDef {
        StructDef {
            name: self.name,
            fields: self.fields.finish(),
        }
    }
}

/// A field whose name is free, and whose type is still to be given.
#[derive(Debug)]
pub struct VacantField<'builder>(VacantPart<'builder, FieldName, FieldDef>);

impl VacantField<'_> {
    pub fn declare(self, type_id: TypeId) {
        self.0.fill(|name: FieldName| FieldDef::new(name, type_id));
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
    /// The enum with all of `variants`, for tests, or `None` if there are none, more than an enum can have, or two of
    /// the same name.
    /// An `EnumDefBuilder` takes them one at a time.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn new(name: EnumName, variants: Vec<VariantDef>) -> Option<Self> {
        let mut builder: EnumDefBuilder = EnumDefBuilder::new(name);
        for variant in variants {
            builder
                .vacant_variant(variant.name)
                .ok()?
                .declare(variant.payload_types);
        }
        builder.finish()
    }

    #[must_use]
    pub const fn name(&self) -> &EnumName {
        &self.name
    }

    #[must_use]
    pub const fn variants(&self) -> &[VariantDef] {
        self.variants.as_slice()
    }

    /// The variant that `variant_index` of this enum stands for.
    ///
    /// # Panics
    ///
    /// If the index is that of another enum, which has more variants.
    #[must_use]
    pub fn variant_at(&self, variant_index: VariantIndex) -> &VariantDef {
        &self.variants[usize::from(variant_index.0)]
    }

    /// The variants in order, each with which variant it is.
    pub fn indexed_variants(&self) -> impl Iterator<Item = (VariantIndex, &VariantDef)> {
        (0..=u16::MAX).map(VariantIndex).zip(&self.variants)
    }

    /// The variant called `name`, if there is one, and which variant it is.
    #[must_use]
    pub fn variant(&self, name: &VariantName) -> Option<(VariantIndex, &VariantDef)> {
        self.indexed_variants()
            .find(|(_, variant): &(VariantIndex, &VariantDef)| variant.name() == name)
    }
}

/// Builds an `EnumDef` one variant at a time.
#[derive(Debug)]
pub struct EnumDefBuilder {
    name: EnumName,
    variants: PartList<VariantName, VariantDef>,
}

impl EnumDefBuilder {
    #[must_use]
    pub fn new(name: EnumName) -> Self {
        Self {
            name,
            variants: PartList::default(),
        }
    }

    /// The place for a variant called `name`.
    ///
    /// # Errors
    ///
    /// If there is a variant of that name already, or if the enum has as many variants as an enum can have.
    pub fn vacant_variant(&mut self, name: VariantName) -> Result<VacantVariant<'_>, VariantRefusal> {
        let is_full: bool = self.variants.part_count() == VariantIndex::COUNT;
        let vacant_part: VacantPart<'_, VariantName, VariantDef> =
            self.variants.vacant(name).ok_or(VariantRefusal::DuplicateName)?;
        if is_full {
            return Err(VariantRefusal::TooManyVariants);
        }
        Ok(VacantVariant(vacant_part))
    }

    /// The enum, or `None` if it has no variants.
    #[must_use]
    pub fn finish(self) -> Option<EnumDef> {
        if self.variants.is_empty() {
            return None;
        }
        Some(EnumDef {
            name: self.name,
            variants: self.variants.finish(),
        })
    }
}

/// Why an enum cannot take another variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VariantRefusal {
    DuplicateName,
    TooManyVariants,
}

/// A variant whose name is free, and whose payload is still to be given.
#[derive(Debug)]
pub struct VacantVariant<'builder>(VacantPart<'builder, VariantName, VariantDef>);

impl VacantVariant<'_> {
    pub fn declare(self, payload_types: Vec<TypeId>) {
        self.0.fill(|name: VariantName| VariantDef::new(name, payload_types));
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
    /// The types of the keys and of the values.
    Map(TypeId, TypeId),
    Set(TypeId),
    Option(TypeId),
}

impl TypeKind {
    /// Which primitive type this is, if it is one.
    #[must_use]
    pub const fn primitive_type(&self) -> Option<PrimitiveType> {
        match self {
            Self::Primitive(primitive_type) => Some(*primitive_type),
            Self::NewType(_)
            | Self::Struct(_)
            | Self::Enum(_)
            | Self::List(_)
            | Self::Map(..)
            | Self::Set(_)
            | Self::Option(_) => None,
        }
    }

    /// The name of the type, if it has one. A type that a built-in type constructor makes does not: a `TypeSpelling`
    /// writes any type.
    #[must_use]
    pub fn name(&self) -> Option<TypeName> {
        match self {
            Self::Primitive(primitive_type) => {
                Some(TypeName::new(primitive_type.name()).expect("primitive type names are valid"))
            }
            Self::NewType(definition) => Some(TypeName::from(definition.name())),
            Self::Struct(definition) => Some(TypeName::from(definition.name())),
            Self::Enum(definition) => Some(TypeName::from(definition.name())),
            Self::List(_) | Self::Map(..) | Self::Set(_) | Self::Option(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn test_a_literal_suffix_leads_back_to_its_type() {
        for primitive_type in PrimitiveType::ALL {
            if let Some(suffix) = primitive_type.literal_suffix() {
                assert_eq!(PrimitiveType::from_literal_suffix(suffix), Some(primitive_type));
            }
        }
        assert_eq!(PrimitiveType::from_literal_suffix(""), None);
        assert_eq!(PrimitiveType::from_literal_suffix("i7"), None);
    }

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
        let numeric: usize = PrimitiveType::ALL
            .iter()
            .filter(|primitive_type| primitive_type.is_numeric())
            .count();
        assert_eq!(numeric, 12);
        assert!(PrimitiveType::F32.is_float() && PrimitiveType::F64.is_float());
        assert!(!PrimitiveType::I32.is_float() && !PrimitiveType::Char.is_float());
    }

    #[test]
    fn test_fields_and_variants_are_found_by_name() {
        let field: fn(&str) -> FieldDef = |name: &str| FieldDef::new(FieldName::new(name).unwrap(), TypeId::F64);
        let point: StructDef = StructDef::new(StructName::new("Point").unwrap(), vec![field("x"), field("y")]).unwrap();
        assert_eq!(
            point.field(&FieldName::new("y").unwrap()),
            Some((FieldIndex(1), &field("y")))
        );
        assert_eq!(point.field(&FieldName::new("z").unwrap()), None);

        let variant: fn(&str) -> VariantDef = |name: &str| VariantDef::new(VariantName::new(name).unwrap(), Vec::new());
        let color: EnumDef =
            EnumDef::new(EnumName::new("Color").unwrap(), vec![variant("Red"), variant("Green")]).unwrap();
        assert_eq!(
            color.variant(&VariantName::new("Green").unwrap()),
            Some((VariantIndex(1), &variant("Green")))
        );
        assert_eq!(color.variant(&VariantName::new("Blue").unwrap()), None);
        assert_eq!(color.indexed_variants().count(), 2);
    }

    #[test]
    fn test_builders_add_only_what_is_declared_under_a_free_name() {
        let name: fn(&str) -> FieldName = |name: &str| FieldName::new(name).unwrap();
        let mut point: StructDefBuilder = StructDefBuilder::new(StructName::new("Point").unwrap());
        // A vacant field that is dropped leaves its name free.
        assert!(point.vacant_field(name("x")).is_some());
        point.vacant_field(name("x")).unwrap().declare(TypeId::F64);
        assert!(point.vacant_field(name("x")).is_none());
        point.vacant_field(name("y")).unwrap().declare(TypeId::I32);
        assert_eq!(
            point.finish().fields(),
            [
                FieldDef::new(name("x"), TypeId::F64),
                FieldDef::new(name("y"), TypeId::I32)
            ]
        );

        let color: EnumName = EnumName::new("Color").unwrap();
        let red: VariantName = VariantName::new("Red").unwrap();
        let mut builder: EnumDefBuilder = EnumDefBuilder::new(color.clone());
        assert!(builder.vacant_variant(red.clone()).is_ok());
        assert_eq!(builder.finish(), None);
        let mut builder: EnumDefBuilder = EnumDefBuilder::new(color);
        builder.vacant_variant(red.clone()).unwrap().declare(Vec::new());
        assert_eq!(builder.vacant_variant(red).err(), Some(VariantRefusal::DuplicateName));
        assert_eq!(builder.finish().unwrap().variants().len(), 1);
    }

    #[test]
    fn test_an_enum_takes_only_as_many_variants_as_there_are_indexes() {
        let name: fn(usize) -> VariantName = |number: usize| VariantName::new(format!("V{number}")).unwrap();
        let mut builder: EnumDefBuilder = EnumDefBuilder::new(EnumName::new("Big").unwrap());
        for number in 0..65_536 {
            builder.vacant_variant(name(number)).unwrap().declare(Vec::new());
        }
        assert_eq!(
            builder.vacant_variant(name(65_536)).err(),
            Some(VariantRefusal::TooManyVariants)
        );
        assert_eq!(
            builder.vacant_variant(name(0)).err(),
            Some(VariantRefusal::DuplicateName)
        );
        let definition: EnumDef = builder.finish().unwrap();
        assert_eq!(
            definition
                .indexed_variants()
                .last()
                .map(|(index, _): (VariantIndex, &VariantDef)| index),
            Some(VariantIndex(u16::MAX))
        );
    }

    #[test]
    fn test_parts_are_selected_by_position() {
        let parts: [char; 2] = ['a', 'b'];
        let selected: Vec<Option<&char>> = PartIndex::all()
            .take(3)
            .map(|index: PartIndex| index.select(&parts))
            .collect();
        assert_eq!(selected, [Some(&'a'), Some(&'b'), None]);
        assert_eq!(PartIndex::from(FieldIndex(1)).select(&parts), Some(&'b'));
    }

    #[test]
    fn test_every_kind_of_type_has_its_name() {
        let kinds: [(TypeKind, &str); 4] = [
            (TypeKind::Primitive(PrimitiveType::I32), "Int32"),
            (
                TypeKind::NewType(NewTypeDef::new(NewTypeName::new("Uuid").unwrap(), TypeId::STRING)),
                "Uuid",
            ),
            (
                TypeKind::Struct(StructDef::new(StructName::new("Point").unwrap(), Vec::new()).unwrap()),
                "Point",
            ),
            (
                TypeKind::Enum(
                    EnumDef::new(
                        EnumName::new("One").unwrap(),
                        vec![VariantDef::new(VariantName::new("Only").unwrap(), Vec::new())],
                    )
                    .unwrap(),
                ),
                "One",
            ),
        ];
        for (kind, name) in kinds {
            assert_eq!(kind.name(), Some(TypeName::new(name).unwrap()));
            assert_eq!(kind.primitive_type(), (name == "Int32").then_some(PrimitiveType::I32));
        }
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
        assert_eq!(EnumDef::new(EnumName::new("Never").unwrap(), Vec::new()), None);
    }

    #[test]
    fn test_duplicate_field_and_variant_names_are_rejected() {
        let field: fn(&str) -> FieldDef = |name: &str| FieldDef::new(FieldName::new(name).unwrap(), TypeId::F64);
        let fields: Vec<FieldDef> = vec![field("x"), field("y"), field("x")];
        assert_eq!(StructDef::new(StructName::new("Point").unwrap(), fields), None);

        let variant: fn(&str) -> VariantDef = |name: &str| VariantDef::new(VariantName::new(name).unwrap(), Vec::new());
        let variants: Vec<VariantDef> = vec![variant("Red"), variant("Green"), variant("Red")];
        assert_eq!(EnumDef::new(EnumName::new("Color").unwrap(), variants), None);
    }

    #[test]
    fn test_types_made_by_a_type_constructor_have_no_name() {
        for kind in [
            TypeKind::List(TypeId::I32),
            TypeKind::Map(TypeId::I32, TypeId::I32),
            TypeKind::Set(TypeId::I32),
            TypeKind::Option(TypeId::I32),
        ] {
            assert_eq!(kind.name(), None);
        }
    }
}

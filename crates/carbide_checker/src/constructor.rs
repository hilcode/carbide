use crate::error::{ArgumentRecipient, CheckErrorKind};
use crate::lookup::TypeLookup;
use carbide_ast::ConstructorKind;
use carbide_parser::{ConstructorName, QualifiedVariant};
use carbide_types::{
    Arity, EnumDef, FieldDef, NewTypeDef, StructDef, TypeId, TypeKind, TypeName, VariantDef, VariantIndex,
};
use std::fmt::{Display, Formatter, Result as FmtResult};
use std::sync::Arc;

/// A way to build values of one type, with the types of the values it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Constructor {
    type_id: TypeId,
    name: ConstructorName,
    kind: ConstructorKind,
    part_type_ids: Vec<TypeId>,
}

impl Constructor {
    /// Looks up a struct, new-type, or enum variant constructor.
    pub(crate) fn resolve(lookup: TypeLookup<'_>, name: &ConstructorName) -> Result<Self, CheckErrorKind> {
        match name {
            ConstructorName::Type(type_name) => Self::resolve_type(lookup, type_name),
            ConstructorName::Variant(variant) => Self::resolve_variant(lookup, variant),
        }
    }

    /// Every way to build a value of `type_id`, in declaration order. There are none for primitive types.
    pub(crate) fn all_of_type(lookup: TypeLookup<'_>, type_id: TypeId) -> Vec<Self> {
        match &*lookup.kind_of(type_id) {
            TypeKind::Primitive(_) => Vec::new(),
            TypeKind::NewType(definition) => vec![Self::new_type(type_id, definition)],
            TypeKind::Struct(definition) => vec![Self::structure(type_id, definition)],
            TypeKind::Enum(definition) => definition
                .indexed_variants()
                .map(|(variant_index, variant): (VariantIndex, &VariantDef)| {
                    Self::variant(type_id, definition, variant_index, variant)
                })
                .collect(),
        }
    }

    pub(crate) const fn type_id(&self) -> TypeId {
        self.type_id
    }

    pub(crate) const fn kind(&self) -> ConstructorKind {
        self.kind
    }

    /// How many arguments or sub-patterns the constructor takes.
    pub(crate) fn arity(&self) -> Arity {
        Arity::of(self.part_type_ids.len())
    }

    /// The types of the arguments, or of the sub-patterns, in order.
    pub(crate) fn part_type_ids(&self) -> &[TypeId] {
        &self.part_type_ids
    }

    pub(crate) const fn name(&self) -> &ConstructorName {
        &self.name
    }

    /// The constructor, as an error about its arguments names it.
    pub(crate) fn recipient(&self) -> ArgumentRecipient {
        ArgumentRecipient::Constructor(self.name.clone())
    }

    fn new_type(type_id: TypeId, definition: &NewTypeDef) -> Self {
        Self {
            type_id,
            name: ConstructorName::Type(TypeName::from(definition.name())),
            kind: ConstructorKind::NewType,
            part_type_ids: vec![definition.wrapped_type_id()],
        }
    }

    fn structure(type_id: TypeId, definition: &StructDef) -> Self {
        Self {
            type_id,
            name: ConstructorName::Type(TypeName::from(definition.name())),
            kind: ConstructorKind::Struct,
            part_type_ids: definition.fields().iter().map(FieldDef::type_id).collect(),
        }
    }

    fn variant(type_id: TypeId, definition: &EnumDef, variant_index: VariantIndex, variant: &VariantDef) -> Self {
        Self {
            type_id,
            name: ConstructorName::Variant(QualifiedVariant::new(definition.name().clone(), variant.name().clone())),
            kind: ConstructorKind::Variant(variant_index),
            part_type_ids: variant.payload_types().to_vec(),
        }
    }

    fn resolve_type(lookup: TypeLookup<'_>, type_name: &TypeName) -> Result<Self, CheckErrorKind> {
        let type_id: TypeId = lookup
            .find(type_name)
            .ok_or_else(|| CheckErrorKind::UnknownConstructor(type_name.clone()))?;
        match &*lookup.kind_of(type_id) {
            TypeKind::Primitive(_) => Err(CheckErrorKind::NotConstructible(type_name.clone())),
            TypeKind::NewType(definition) => Ok(Self::new_type(type_id, definition)),
            TypeKind::Struct(definition) => Ok(Self::structure(type_id, definition)),
            TypeKind::Enum(definition) => {
                let first: &VariantDef = definition.variants().first().expect("an enum has a variant");
                let example: QualifiedVariant = QualifiedVariant::new(definition.name().clone(), first.name().clone());
                Err(CheckErrorKind::EnumNeedsVariant { example })
            }
        }
    }

    fn resolve_variant(lookup: TypeLookup<'_>, variant: &QualifiedVariant) -> Result<Self, CheckErrorKind> {
        let enum_name: TypeName = TypeName::from(variant.enum_name());
        let type_id: TypeId = lookup
            .find(&enum_name)
            .ok_or_else(|| CheckErrorKind::UnknownType(enum_name.clone()))?;
        let type_kind: Arc<TypeKind> = lookup.kind_of(type_id);
        let TypeKind::Enum(definition) = &*type_kind else {
            return Err(CheckErrorKind::NotAnEnum(enum_name));
        };
        let (variant_index, found): (VariantIndex, &VariantDef) = definition
            .variant(variant.variant_name())
            .ok_or_else(|| CheckErrorKind::UnknownVariant {
                enum_name: variant.enum_name().clone(),
                variant_name: variant.variant_name().clone(),
            })?;
        Ok(Self::variant(type_id, definition, variant_index, found))
    }
}

/// The name of the constructor, as source text writes it.
impl Display for Constructor {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        self.name.fmt(formatter)
    }
}

#[cfg(test)]
mod tests {
    use crate::checker::Checker;

    const TYPES: &str = "(new-type Id Int32) (struct Pair (a Int32) (b Bool)) (enum Shape (Circle Int32) (Point))\n";

    #[test]
    fn test_constructions_of_every_kind() {
        for (result, body) in [
            ("Id", "(Id 1i32)"),
            ("Pair", "(Pair 1i32 true)"),
            ("Shape", "(Shape::Circle 1i32)"),
            ("Shape", "Shape::Point"),
        ] {
            Checker::accept(&format!("{TYPES}(function f () {result} {body})"));
        }
    }

    #[test]
    fn test_invalid_constructions() {
        // The body starts in column 22.
        for (body, column, message) in [
            ("(Missing)", 23, "Constructor `Missing` is not defined at this point"),
            ("(Missing::Case)", 23, "Type `Missing` is not defined at this point"),
            ("(Pair::Case)", 23, "`Pair` is not an enum, so it has no variants"),
            ("(Shape::Square)", 23, "Enum `Shape` has no variant `Square`"),
            ("(Int32 1i32)", 23, "`Int32` is a primitive type and has no constructor"),
            (
                "Shape",
                22,
                "Enum `Shape` has no constructor of its own; write one of its variants, such as `Shape::Circle`",
            ),
            (
                "(Pair 1i32)",
                22,
                "Wrong number of arguments for `Pair`: expected 2, found 1",
            ),
            (
                "(Shape::Point 1i32)",
                22,
                "Wrong number of arguments for `Shape::Point`: expected 0, found 1",
            ),
        ] {
            let source: String = format!("{TYPES}(function f () Int32 {body})");
            assert_eq!(Checker::reject(&source), format!("2:{column}: {message}"));
        }
        let source: String = format!("{TYPES}(function f () Pair (Pair 1i32 2i32))");
        assert_eq!(Checker::reject(&source), "2:32: Expected type `Bool`, found `Int32`");
    }
}

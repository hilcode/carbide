use crate::error::CheckErrorKind;
use crate::type_lookup::TypeLookup;
use carbide_ast::PatternConstructor;
use carbide_parser::{ConstructorName, TypeName};
use carbide_types::{EnumDef, FieldDef, TypeId, TypeKind, VariantDef, VariantIndex, VariantName};
use smol_str::{format_smolstr, SmolStr};
use std::sync::Arc;

const QUALIFIER_SEPARATOR: &str = "::";
const OPTION: &str = "Option";
const SOME_VARIANT: &str = "Some";
const NONE_VARIANT: &str = "None";
pub(crate) const SOME: &str = "Option::Some";
pub(crate) const NONE: &str = "Option::None";

/// A way to build values of one type, with the types of the values it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedConstructor {
    constructor: PatternConstructor,
    display_name: SmolStr,
    part_type_ids: Vec<TypeId>,
}

/// Which variant of the built-in `Option` the constructor names, if it names one.
pub(crate) fn option_variant_index(constructor: &ConstructorName) -> Option<VariantIndex> {
    let ConstructorName::Variant {
        enum_name,
        variant_name,
    } = constructor
    else {
        return None;
    };
    if *enum_name != *OPTION {
        None
    } else if *variant_name == *SOME_VARIANT {
        Some(VariantIndex::SOME)
    } else if *variant_name == *NONE_VARIANT {
        Some(VariantIndex::NONE)
    } else {
        None
    }
}

impl ResolvedConstructor {
    /// Looks up a struct, new-type, or enum variant constructor.
    pub(crate) fn resolve(lookup: TypeLookup<'_>, constructor: &ConstructorName) -> Result<Self, CheckErrorKind> {
        match constructor {
            ConstructorName::Type(name) => Self::resolve_type(lookup, name),
            // `Option` is not an enum a program can look up; only its two variants are constructors.
            ConstructorName::Variant { enum_name, .. } if *enum_name == *OPTION => {
                Err(CheckErrorKind::UnknownConstructor(format_smolstr!("{constructor}")))
            }
            ConstructorName::Variant {
                enum_name,
                variant_name,
            } => Self::resolve_variant(lookup, enum_name, variant_name),
        }
    }

    /// Resolves a constructor written in a pattern that matches values of type `matched_type_id`. `Option::Some` and
    /// `Option::None` belong to whichever `Option` type is matched, so they can only be resolved with that type.
    pub(crate) fn resolve_in_pattern(
        lookup: TypeLookup<'_>,
        constructor: &ConstructorName,
        matched_type_id: TypeId,
    ) -> Result<Self, CheckErrorKind> {
        let Some(variant_index) = option_variant_index(constructor) else {
            return Self::resolve(lookup, constructor);
        };
        let TypeKind::Option(_) = &*lookup.kind_of(matched_type_id) else {
            return Err(CheckErrorKind::NotAnOption(lookup.name_of(matched_type_id)));
        };
        Ok(Self::all_of_type(lookup, matched_type_id)
            .into_iter()
            .find(|candidate: &Self| candidate.is_variant(variant_index))
            .expect("an option type has the constructors `Option::Some` and `Option::None`"))
    }

    /// Every way to build a value of `type_id`, in declaration order. Empty for types that patterns cannot take
    /// apart, such as the primitive ones.
    pub(crate) fn all_of_type(lookup: TypeLookup<'_>, type_id: TypeId) -> Vec<Self> {
        match &*lookup.kind_of(type_id) {
            TypeKind::Struct(definition) => vec![Self {
                constructor: PatternConstructor::Struct {
                    struct_type_id: type_id,
                },
                display_name: lookup.name_of(type_id),
                part_type_ids: definition.fields().iter().map(FieldDef::type_id).collect(),
            }],
            TypeKind::NewType(definition) => vec![Self {
                constructor: PatternConstructor::NewType { new_type_id: type_id },
                display_name: lookup.name_of(type_id),
                part_type_ids: vec![definition.wrapped_type_id()],
            }],
            TypeKind::Enum(definition) => definition
                .indexed_variants()
                .map(|(variant_index, variant)| Self::variant(type_id, definition, variant_index, variant))
                .collect(),
            TypeKind::Option(element_type_id) => [VariantIndex::NONE, VariantIndex::SOME]
                .into_iter()
                .map(|variant_index: VariantIndex| Self::option_variant(type_id, *element_type_id, variant_index))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn is_variant(&self, expected_index: VariantIndex) -> bool {
        matches!(self.constructor, PatternConstructor::Variant { variant_index, .. } if variant_index == expected_index)
    }

    fn option_variant(option_type_id: TypeId, element_type_id: TypeId, variant_index: VariantIndex) -> Self {
        let (display_name, part_type_ids): (&str, Vec<TypeId>) = if variant_index == VariantIndex::NONE {
            (NONE, Vec::new())
        } else {
            (SOME, vec![element_type_id])
        };
        Self {
            constructor: PatternConstructor::Variant {
                enum_type_id: option_type_id,
                variant_index,
            },
            display_name: SmolStr::new(display_name),
            part_type_ids,
        }
    }

    pub(crate) const fn constructor(&self) -> PatternConstructor {
        self.constructor
    }

    pub(crate) fn display_name(&self) -> &SmolStr {
        &self.display_name
    }

    /// The types of the arguments, or of the sub-patterns, in order.
    pub(crate) fn part_type_ids(&self) -> &[TypeId] {
        &self.part_type_ids
    }

    fn variant(enum_type_id: TypeId, definition: &EnumDef, variant_index: VariantIndex, variant: &VariantDef) -> Self {
        Self {
            constructor: PatternConstructor::Variant {
                enum_type_id,
                variant_index,
            },
            display_name: format_smolstr!("{}{QUALIFIER_SEPARATOR}{}", definition.name(), variant.name()),
            part_type_ids: variant.payload_types().to_vec(),
        }
    }

    fn resolve_type(lookup: TypeLookup<'_>, name: &TypeName) -> Result<Self, CheckErrorKind> {
        let name: SmolStr = format_smolstr!("{name}");
        let type_id: TypeId = lookup
            .find(&name)
            .ok_or_else(|| CheckErrorKind::UnknownConstructor(name.clone()))?;
        if matches!(&*lookup.kind_of(type_id), TypeKind::Enum(_)) {
            return Err(CheckErrorKind::EnumNeedsVariant(name.clone()));
        }
        Self::all_of_type(lookup, type_id)
            .pop()
            .ok_or_else(|| CheckErrorKind::NotConstructible(name.clone()))
    }

    fn resolve_variant(
        lookup: TypeLookup<'_>,
        enum_name: &TypeName,
        variant_name: &VariantName,
    ) -> Result<Self, CheckErrorKind> {
        let enum_text: SmolStr = format_smolstr!("{enum_name}");
        let enum_type_id: TypeId = lookup
            .find(&enum_text)
            .ok_or_else(|| CheckErrorKind::UnknownType(enum_text.clone()))?;
        let kind: Arc<TypeKind> = lookup.kind_of(enum_type_id);
        let TypeKind::Enum(definition) = &*kind else {
            return Err(CheckErrorKind::NotAnEnum(enum_text));
        };
        let (variant_index, variant) = definition
            .indexed_variants()
            .find(|(_, variant): &(VariantIndex, &VariantDef)| variant.name() == variant_name)
            .ok_or_else(|| CheckErrorKind::UnknownVariant {
                enum_name: enum_text,
                variant_name: format_smolstr!("{variant_name}"),
            })?;
        Ok(Self::variant(enum_type_id, definition, variant_index, variant))
    }
}

#[cfg(test)]
mod tests {
    use super::ResolvedConstructor;
    use crate::error::CheckErrorKind;
    use crate::test_support::{constructor, TypeFixture};
    use carbide_ast::PatternConstructor;
    use carbide_types::{TypeId, VariantIndex};
    use smol_str::SmolStr;

    fn resolve(fixture: &TypeFixture, text: &str) -> Result<ResolvedConstructor, CheckErrorKind> {
        ResolvedConstructor::resolve(fixture.lookup(), &constructor(text))
    }

    fn fixture() -> TypeFixture {
        TypeFixture::new(
            "(struct Empty) (struct Point (x Float64) (y Float64)) (new-type UserId String) \
             (enum Shape (Circle Float64) (Rectangle Float64 Float64) (Dot))",
        )
    }

    #[test]
    fn test_struct_with_zero_and_many_fields() {
        let fixture: TypeFixture = fixture();
        let empty: ResolvedConstructor = resolve(&fixture, "Empty").unwrap();
        assert_eq!(empty.part_type_ids(), &[] as &[TypeId]);
        assert_eq!(empty.display_name(), "Empty");
        assert_eq!(
            empty.constructor(),
            PatternConstructor::Struct {
                struct_type_id: fixture.type_id("Empty")
            }
        );
        let point: ResolvedConstructor = resolve(&fixture, "Point").unwrap();
        assert_eq!(point.part_type_ids(), &[TypeId::F64, TypeId::F64]);
    }

    #[test]
    fn test_new_type_wraps_one_value() {
        let fixture: TypeFixture = fixture();
        let user_id: ResolvedConstructor = resolve(&fixture, "UserId").unwrap();
        assert_eq!(user_id.part_type_ids(), &[TypeId::STRING]);
        assert_eq!(
            user_id.constructor(),
            PatternConstructor::NewType {
                new_type_id: fixture.type_id("UserId")
            }
        );
    }

    #[test]
    fn test_variants_with_zero_one_and_many_payloads() {
        let fixture: TypeFixture = fixture();
        let shape: TypeId = fixture.type_id("Shape");
        for (text, variant_name, payload_count) in [
            ("Shape::Circle", "Circle", 1),
            ("Shape::Rectangle", "Rectangle", 2),
            ("Shape::Dot", "Dot", 0),
        ] {
            let variant: ResolvedConstructor = resolve(&fixture, text).unwrap();
            assert_eq!(
                variant.constructor(),
                PatternConstructor::Variant {
                    enum_type_id: shape,
                    variant_index: fixture.variant_index("Shape", variant_name)
                }
            );
            assert_eq!(variant.part_type_ids().len(), payload_count);
            assert_eq!(variant.display_name(), text);
        }
    }

    #[test]
    fn test_all_constructors_of_a_type() {
        let fixture: TypeFixture = fixture();
        let names: fn(&TypeFixture, &str) -> Vec<String> = |fixture: &TypeFixture, type_name: &str| {
            ResolvedConstructor::all_of_type(fixture.lookup(), fixture.type_id(type_name))
                .iter()
                .map(|constructor: &ResolvedConstructor| constructor.display_name().to_string())
                .collect()
        };
        assert_eq!(
            names(&fixture, "Shape"),
            ["Shape::Circle", "Shape::Rectangle", "Shape::Dot"]
        );
        assert_eq!(names(&fixture, "Point"), ["Point"]);
        assert_eq!(names(&fixture, "UserId"), ["UserId"]);
        assert!(names(&fixture, "Int32").is_empty());
    }

    #[test]
    fn test_rejected_constructors() {
        let fixture: TypeFixture = fixture();
        let rejections: Vec<(&str, CheckErrorKind)> = vec![
            ("Missing", CheckErrorKind::UnknownConstructor(SmolStr::new("Missing"))),
            ("Int32", CheckErrorKind::NotConstructible(SmolStr::new("Int32"))),
            ("Shape", CheckErrorKind::EnumNeedsVariant(SmolStr::new("Shape"))),
            ("Missing::Circle", CheckErrorKind::UnknownType(SmolStr::new("Missing"))),
            ("Point::Circle", CheckErrorKind::NotAnEnum(SmolStr::new("Point"))),
            (
                "Shape::Square",
                CheckErrorKind::UnknownVariant {
                    enum_name: SmolStr::new("Shape"),
                    variant_name: SmolStr::new("Square"),
                },
            ),
        ];
        for (text, expected) in rejections {
            assert_eq!(resolve(&fixture, text), Err(expected), "{text}");
        }
    }

    #[test]
    fn test_option_constructors() {
        let fixture: TypeFixture = fixture();
        let option: TypeId = fixture.registry().get_or_register_option(TypeId::F64);
        let constructors: Vec<ResolvedConstructor> = ResolvedConstructor::all_of_type(fixture.lookup(), option);
        let summary: Vec<(String, usize)> = constructors
            .iter()
            .map(|constructor: &ResolvedConstructor| {
                (
                    constructor.display_name().to_string(),
                    constructor.part_type_ids().len(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![("Option::None".to_owned(), 0), ("Option::Some".to_owned(), 1)]
        );
        assert_eq!(constructors[1].part_type_ids(), &[TypeId::F64]);
        assert_eq!(
            constructors[0].constructor(),
            PatternConstructor::Variant {
                enum_type_id: option,
                variant_index: VariantIndex::NONE
            }
        );
        assert_eq!(
            constructors[1].constructor(),
            PatternConstructor::Variant {
                enum_type_id: option,
                variant_index: VariantIndex::SOME
            }
        );
    }

    #[test]
    fn test_option_constructors_in_patterns_belong_to_the_matched_type() {
        let fixture: TypeFixture = fixture();
        let option: TypeId = fixture.registry().get_or_register_option(TypeId::F64);
        for (text, part_count) in [("Option::Some", 1), ("Option::None", 0)] {
            let resolved: ResolvedConstructor =
                ResolvedConstructor::resolve_in_pattern(fixture.lookup(), &constructor(text), option).unwrap();
            assert_eq!(resolved.constructor().type_id(), option);
            assert_eq!(resolved.display_name(), text);
            assert_eq!(resolved.part_type_ids().len(), part_count);
        }
        assert_eq!(
            ResolvedConstructor::resolve_in_pattern(fixture.lookup(), &constructor("Option::Some"), TypeId::F64),
            Err(CheckErrorKind::NotAnOption(SmolStr::new("Float64")))
        );
        let point: TypeId = fixture.type_id("Point");
        assert_eq!(
            ResolvedConstructor::resolve_in_pattern(fixture.lookup(), &constructor("Point"), point)
                .unwrap()
                .display_name(),
            "Point"
        );
    }
}

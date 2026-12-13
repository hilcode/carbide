use crate::name::VariableName;
use carbide_types::{TypeId, VariantIndex};

/// The constructor that a pattern matches against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternConstructor {
    NewType {
        new_type_id: TypeId,
    },
    Struct {
        struct_type_id: TypeId,
    },
    Variant {
        enum_type_id: TypeId,
        variant_index: VariantIndex,
    },
}

impl PatternConstructor {
    /// The type of the values that this constructor builds and matches.
    #[must_use]
    pub const fn type_id(self) -> TypeId {
        match self {
            Self::NewType { new_type_id } => new_type_id,
            Self::Struct { struct_type_id } => struct_type_id,
            Self::Variant { enum_type_id, .. } => enum_type_id,
        }
    }
}

/// The pattern of one arm of a `match`.
#[derive(Debug, Clone, PartialEq)]
pub enum MatchPattern {
    /// Matches any value and names it.
    Binding {
        variable_name: VariableName,
        type_id: TypeId,
    },
    /// Matches the values built by `constructor`, whose parts match `fields`.
    Constructor {
        constructor: PatternConstructor,
        fields: Vec<MatchPattern>,
    },
}

impl MatchPattern {
    /// The type of the values that this pattern matches.
    #[must_use]
    pub fn type_id(&self) -> TypeId {
        match self {
            Self::Binding { type_id, .. } => *type_id,
            Self::Constructor { constructor, .. } => constructor.type_id(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MatchPattern, PatternConstructor};
    use carbide_types::{EnumDef, NewTypeDef, StructDef, TypeId, TypeRegistry, VariantDef, VariantIndex};

    struct Types {
        shape: TypeId,
        point: TypeId,
        user_id: TypeId,
        point_variant: VariantIndex,
    }

    fn types() -> Types {
        let registry: TypeRegistry = TypeRegistry::new();
        let shape_definition: EnumDef = EnumDef::new(
            "Shape",
            vec![
                VariantDef::new("Circle", vec![TypeId::F64]),
                VariantDef::new("Point", Vec::new()),
            ],
        );
        let point_variant: VariantIndex = shape_definition.variant_index(&"Point".into()).unwrap();
        Types {
            shape: registry.register_enum(shape_definition).unwrap(),
            point: registry.register_struct(StructDef::new("Point", Vec::new())).unwrap(),
            user_id: registry
                .register_new_type(NewTypeDef::new("UserId", TypeId::STRING))
                .unwrap(),
            point_variant,
        }
    }

    #[test]
    fn test_constructor_type_ids() {
        let types: Types = types();
        assert_eq!(
            PatternConstructor::Variant {
                enum_type_id: types.shape,
                variant_index: types.point_variant
            }
            .type_id(),
            types.shape
        );
        assert_eq!(
            PatternConstructor::Struct {
                struct_type_id: types.point
            }
            .type_id(),
            types.point
        );
        assert_eq!(
            PatternConstructor::NewType {
                new_type_id: types.user_id
            }
            .type_id(),
            types.user_id
        );
    }

    #[test]
    fn test_pattern_type_ids() {
        let types: Types = types();
        let binding: MatchPattern = MatchPattern::Binding {
            variable_name: "radius".into(),
            type_id: TypeId::F64,
        };
        assert_eq!(binding.type_id(), TypeId::F64);
        let constructor: MatchPattern = MatchPattern::Constructor {
            constructor: PatternConstructor::Struct {
                struct_type_id: types.point,
            },
            fields: vec![binding],
        };
        assert_eq!(constructor.type_id(), types.point);
    }
}

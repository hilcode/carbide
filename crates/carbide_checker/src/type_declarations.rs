use crate::error::{CheckError, CheckErrorKind};
use crate::type_lookup::{TypeLookup, RESERVED_TYPE_NAMES};
use carbide_parser::{
    Definition, EnumDeclaration, NewTypeDeclaration, Span, Spanned, StructDeclaration, SyntaxTree, TypeName,
    TypeReference,
};
use carbide_types::{
    EnumDef, FieldDef, FieldName, NewTypeDef, StructDef, TypeError, TypeId, TypeRegistry, VariantDef, VariantName,
};
use smol_str::{format_smolstr, SmolStr};
use std::collections::{HashMap, HashSet};

/// The most fields a struct, and the most variants an enum, may have.
const MEMBER_LIMIT: usize = u16::MAX as usize;

/// A type definition of the syntax tree.
#[derive(Clone, Copy)]
enum Declaration<'tree> {
    NewType(&'tree NewTypeDeclaration),
    Struct(&'tree StructDeclaration),
    Enum(&'tree EnumDeclaration),
}

impl<'tree> Declaration<'tree> {
    fn of(definition: &'tree Definition) -> Option<Self> {
        match definition {
            Definition::NewType(declaration) => Some(Self::NewType(declaration)),
            Definition::Struct(declaration) => Some(Self::Struct(declaration)),
            Definition::Enum(declaration) => Some(Self::Enum(declaration)),
            Definition::Function(_) | Definition::HostFunction(_) => None,
        }
    }

    fn name(self) -> (SmolStr, Span) {
        match self {
            Self::NewType(declaration) => (declaration.name().item().to_string().into(), declaration.name().span()),
            Self::Struct(declaration) => (declaration.name().item().to_string().into(), declaration.name().span()),
            Self::Enum(declaration) => (declaration.name().item().to_string().into(), declaration.name().span()),
        }
    }

    /// Rejects repeated or excessive fields and variants.
    fn validate_members(self) -> Result<(), CheckError> {
        match self {
            Self::NewType(_) => Ok(()),
            Self::Struct(declaration) => Self::validate_struct(declaration),
            Self::Enum(declaration) => Self::validate_enum(declaration),
        }
    }

    fn validate_struct(declaration: &StructDeclaration) -> Result<(), CheckError> {
        let struct_name: SmolStr = declaration.name().item().to_string().into();
        if declaration.fields().len() > MEMBER_LIMIT {
            return Err(Self::too_many(&struct_name, "fields", declaration.name().span()));
        }
        let mut seen: HashSet<&FieldName> = HashSet::new();
        for field in declaration.fields() {
            if !seen.insert(field.name().item()) {
                let kind: CheckErrorKind = CheckErrorKind::DuplicateField {
                    struct_name,
                    field_name: field.name().item().clone(),
                };
                return Err(CheckError::new(kind, field.name().span()));
            }
        }
        Ok(())
    }

    fn validate_enum(declaration: &EnumDeclaration) -> Result<(), CheckError> {
        let enum_name: SmolStr = declaration.name().item().to_string().into();
        if declaration.variants().len() > MEMBER_LIMIT {
            return Err(Self::too_many(&enum_name, "variants", declaration.name().span()));
        }
        let mut seen: HashSet<&VariantName> = HashSet::new();
        for variant in declaration.variants() {
            if !seen.insert(variant.name().item()) {
                let kind: CheckErrorKind = CheckErrorKind::DuplicateVariant {
                    enum_name,
                    variant_name: variant.name().item().clone(),
                };
                return Err(CheckError::new(kind, variant.name().span()));
            }
        }
        Ok(())
    }

    fn too_many(type_name: &SmolStr, members: &'static str, span: Span) -> CheckError {
        let kind: CheckErrorKind = CheckErrorKind::TooManyMembers {
            type_name: type_name.clone(),
            members,
            limit: MEMBER_LIMIT,
        };
        CheckError::new(kind, span)
    }
}

/// How far the registration of one type definition has got.
#[derive(Clone, Copy)]
enum Registration {
    Pending,
    /// The definition is being registered, so a reference to it from its own parts is a cycle.
    InProgress,
    Registered(TypeId),
}

/// Registers the types that a program defines. A type may use types defined after it, so definitions are
/// registered after the definitions they use.
pub(crate) struct TypeDeclarations<'tree, 'registry> {
    registry: &'registry TypeRegistry,
    declarations: Vec<Declaration<'tree>>,
    index_by_name: HashMap<SmolStr, usize>,
    registrations: Vec<Registration>,
}

impl<'tree, 'registry> TypeDeclarations<'tree, 'registry> {
    /// Registers every type definition of `tree`. Returns their identifiers in source order.
    pub(crate) fn register(
        tree: &'tree SyntaxTree,
        registry: &'registry TypeRegistry,
    ) -> Result<Vec<TypeId>, CheckError> {
        let declarations: Vec<Declaration<'tree>> = tree
            .definitions()
            .iter()
            .filter_map(|definition: &Spanned<Definition>| Declaration::of(definition.item()))
            .collect();
        let mut index_by_name: HashMap<SmolStr, usize> = HashMap::new();
        for (index, declaration) in declarations.iter().enumerate() {
            let (name, span): (SmolStr, Span) = declaration.name();
            if RESERVED_TYPE_NAMES.contains(&name.as_str()) {
                return Err(CheckError::new(CheckErrorKind::ReservedTypeName(name), span));
            }
            if registry.find_type_id(&name).is_some() || index_by_name.insert(name.clone(), index).is_some() {
                return Err(CheckError::new(CheckErrorKind::DuplicateType(name), span));
            }
            declaration.validate_members()?;
        }
        let count: usize = declarations.len();
        let mut registration: Self = Self {
            registry,
            declarations,
            index_by_name,
            registrations: vec![Registration::Pending; count],
        };
        (0..count)
            .map(|index: usize| registration.register_declaration(index))
            .collect()
    }

    fn register_declaration(&mut self, index: usize) -> Result<TypeId, CheckError> {
        if let Registration::Registered(type_id) = self.registrations[index] {
            return Ok(type_id);
        }
        self.registrations[index] = Registration::InProgress;
        let type_id: TypeId = self.register_new(self.declarations[index])?;
        self.registrations[index] = Registration::Registered(type_id);
        Ok(type_id)
    }

    fn register_new(&mut self, declaration: Declaration<'tree>) -> Result<TypeId, CheckError> {
        let registry: &TypeRegistry = self.registry;
        let registered: Result<TypeId, TypeError> = match declaration {
            Declaration::NewType(declaration) => {
                let wrapped_type_id: TypeId = self.resolve(declaration.wrapped_type())?;
                registry.register_new_type(NewTypeDef::new(declaration.name().item().clone(), wrapped_type_id))
            }
            Declaration::Struct(declaration) => {
                let mut fields: Vec<FieldDef> = Vec::new();
                for field in declaration.fields() {
                    let field_type_id: TypeId = self.resolve(field.declared_type())?;
                    fields.push(FieldDef::new(field.name().item().clone(), field_type_id));
                }
                registry.register_struct(StructDef::new(declaration.name().item().clone(), fields))
            }
            Declaration::Enum(declaration) => {
                let mut variants: Vec<VariantDef> = Vec::new();
                for variant in declaration.variants() {
                    let mut payload_type_ids: Vec<TypeId> = Vec::new();
                    for payload_type in variant.payload_types() {
                        payload_type_ids.push(self.resolve(payload_type)?);
                    }
                    variants.push(VariantDef::new(variant.name().item().clone(), payload_type_ids));
                }
                registry.register_enum(EnumDef::new(declaration.name().item().clone(), variants))
            }
        };
        Ok(registered.expect("names are unique and cycles were rejected before registering"))
    }

    /// The type that `reference` names, registering the definition it refers to first if that is still
    /// pending. A reference to a definition that is being registered closes a cycle.
    fn resolve(&mut self, reference: &Spanned<TypeReference>) -> Result<TypeId, CheckError> {
        let name: &TypeName = match reference.item() {
            TypeReference::Unit => return Ok(TypeId::UNIT),
            TypeReference::Applied { constructor, arguments } => {
                let mut argument_type_ids: Vec<TypeId> = Vec::new();
                for argument in arguments {
                    argument_type_ids.push(self.resolve(argument)?);
                }
                return TypeLookup::new(self.registry).resolve_applied(
                    constructor,
                    &argument_type_ids,
                    reference.span(),
                );
            }
            TypeReference::Named(name) => name,
        };
        let name: SmolStr = format_smolstr!("{name}");
        let Some(&index) = self.index_by_name.get(&name) else {
            return TypeLookup::new(self.registry).resolve(reference);
        };
        if matches!(self.registrations[index], Registration::InProgress) {
            let kind: CheckErrorKind = CheckErrorKind::RecursiveType(name);
            return Err(CheckError::new(kind, reference.span()));
        }
        self.register_declaration(index)
    }
}

#[cfg(test)]
mod tests {
    use super::{TypeDeclarations, MEMBER_LIMIT};
    use crate::error::{CheckError, CheckErrorKind};
    use carbide_parser::SyntaxTree;
    use carbide_types::{TypeId, TypeKind, TypeRegistry};
    use smol_str::SmolStr;

    fn register(source: &str) -> (TypeRegistry, Result<Vec<TypeId>, CheckError>) {
        let tree: SyntaxTree = SyntaxTree::parse(source).unwrap();
        let registry: TypeRegistry = TypeRegistry::new();
        let result: Result<Vec<TypeId>, CheckError> = TypeDeclarations::register(&tree, &registry);
        (registry, result)
    }

    fn error_kind(source: &str) -> CheckErrorKind {
        register(source).1.unwrap_err().kind().clone()
    }

    #[test]
    fn test_zero_definitions() {
        assert_eq!(register("").1, Ok(Vec::new()));
        assert_eq!(register("(function main () () ())").1, Ok(Vec::new()));
    }

    #[test]
    fn test_one_definition_of_each_kind() {
        for (source, name) in [
            ("(new-type UserId String)", "UserId"),
            ("(struct Point (x Float64))", "Point"),
            ("(enum Shape (Dot))", "Shape"),
        ] {
            let (registry, result): (TypeRegistry, _) = register(source);
            assert_eq!(result.unwrap(), vec![registry.find_type_id(name).unwrap()], "{source}");
        }
    }

    #[test]
    fn test_many_definitions_are_returned_in_source_order() {
        let (registry, result): (TypeRegistry, _) =
            register("(struct Outer (inner Inner)) (struct Inner) (new-type Id Inner)");
        let expected: Vec<TypeId> = ["Outer", "Inner", "Id"]
            .into_iter()
            .map(|name: &str| registry.find_type_id(name).unwrap())
            .collect();
        assert_eq!(result.unwrap(), expected);
    }

    #[test]
    fn test_definitions_may_use_later_definitions() {
        let (registry, result): (TypeRegistry, _) = register(
            "(enum Command (Move Point) (Stop)) (struct Point (x Coordinate) (y Coordinate)) (new-type Coordinate Float64)",
        );
        result.unwrap();
        let point: TypeId = registry.find_type_id("Point").unwrap();
        let coordinate: TypeId = registry.find_type_id("Coordinate").unwrap();
        assert!(matches!(
            registry.get_kind(point).as_deref(),
            Some(TypeKind::Struct(definition)) if definition.fields()[0].type_id() == coordinate
        ));
    }

    #[test]
    fn test_unit_fields_and_payloads() {
        let (registry, result): (TypeRegistry, _) = register("(struct Marker (nothing ())) (enum Signal (Ping ()))");
        result.unwrap();
        assert!(registry.find_type_id("Marker").is_some());
        assert!(registry.find_type_id("Signal").is_some());
    }

    #[test]
    fn test_duplicate_type_names() {
        let duplicate: CheckErrorKind = CheckErrorKind::DuplicateType(SmolStr::new("Point"));
        assert_eq!(error_kind("(struct Point) (struct Point)"), duplicate);
        assert_eq!(error_kind("(struct Point) (enum Point)"), duplicate);
        assert_eq!(error_kind("(struct Point) (new-type Point String)"), duplicate);
        assert_eq!(
            error_kind("(struct Bool)"),
            CheckErrorKind::DuplicateType(SmolStr::new("Bool"))
        );
    }

    #[test]
    fn test_duplicate_error_points_at_second_name() {
        let error: CheckError = register("(struct Point)\n(struct Point)").1.unwrap_err();
        assert_eq!(error.span().start().line(), 2);
        assert_eq!(error.span().start().column(), 9);
    }

    #[test]
    fn test_unknown_types() {
        let unknown: CheckErrorKind = CheckErrorKind::UnknownType(SmolStr::new("Missing"));
        assert_eq!(error_kind("(new-type Wrapper Missing)"), unknown);
        assert_eq!(error_kind("(struct Point (x Missing))"), unknown);
        assert_eq!(error_kind("(enum Shape (Circle Missing))"), unknown);
    }

    #[test]
    fn test_recursive_types() {
        let recursive: fn(&str) -> CheckErrorKind = |name: &str| CheckErrorKind::RecursiveType(SmolStr::new(name));
        assert_eq!(error_kind("(struct Node (next Node))"), recursive("Node"));
        assert_eq!(error_kind("(new-type Loop Loop)"), recursive("Loop"));
        assert_eq!(error_kind("(enum Tree (Leaf) (Branch Tree))"), recursive("Tree"));
        assert_eq!(error_kind("(struct A (b B)) (struct B (a A))"), recursive("A"));
        assert_eq!(
            error_kind("(struct A (b B)) (struct B (c C)) (enum C (Back A))"),
            recursive("A")
        );
    }

    #[test]
    fn test_types_that_contain_themselves_through_collections_are_recursive_too() {
        let recursive: CheckErrorKind = CheckErrorKind::RecursiveType(SmolStr::new("Node"));
        assert_eq!(error_kind("(struct Node (children (List Node)))"), recursive);
        assert_eq!(
            error_kind("(enum Node (Leaf) (Inner (Map String (Option Node))))"),
            recursive
        );
    }

    #[test]
    fn test_the_same_type_may_be_used_twice_without_being_recursive() {
        let (_, result): (TypeRegistry, _) = register("(struct Pair (first Point) (second Point)) (struct Point)");
        assert!(result.is_ok());
    }

    #[test]
    fn test_duplicate_members() {
        assert_eq!(
            error_kind("(struct Point (x Float64) (x Float64))"),
            CheckErrorKind::DuplicateField {
                struct_name: SmolStr::new("Point"),
                field_name: "x".into(),
            }
        );
        assert_eq!(
            error_kind("(enum Shape (Dot) (Dot))"),
            CheckErrorKind::DuplicateVariant {
                enum_name: SmolStr::new("Shape"),
                variant_name: "Dot".into(),
            }
        );
    }

    #[test]
    fn test_member_limit() {
        let fields: String = (0..=MEMBER_LIMIT)
            .map(|index: usize| format!("(f{index} Bool)"))
            .collect();
        let too_many: fn(&'static str, &str) -> CheckErrorKind =
            |members: &'static str, name: &str| CheckErrorKind::TooManyMembers {
                type_name: SmolStr::new(name),
                members,
                limit: MEMBER_LIMIT,
            };
        assert_eq!(
            error_kind(&format!("(struct Wide {fields})")),
            too_many("fields", "Wide")
        );
        let variants: String = (0..=MEMBER_LIMIT).map(|index: usize| format!("(V{index})")).collect();
        assert_eq!(
            error_kind(&format!("(enum Many {variants})")),
            too_many("variants", "Many")
        );
        let at_limit: String = (0..MEMBER_LIMIT)
            .map(|index: usize| format!("(f{index} Bool)"))
            .collect();
        assert!(register(&format!("(struct Wide {at_limit})")).1.is_ok());
    }
}

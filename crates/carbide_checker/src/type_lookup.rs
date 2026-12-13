use crate::error::{CheckError, CheckErrorKind};
use carbide_parser::{Span, Spanned, TypeName, TypeReference};
use carbide_types::{TypeId, TypeKind, TypeRegistry};
use smol_str::{format_smolstr, SmolStr};
use std::sync::Arc;

/// The names that the language gives to types or constructors itself. A program cannot define a type of the same
/// name: `Option::Some` and `Option::None` are the constructors of `Option`.
pub(crate) const RESERVED_TYPE_NAMES: [&str; 4] = ["List", "Map", "Set", "Option"];

/// A built-in type that takes types as arguments, such as `List`.
#[derive(Clone, Copy)]
enum TypeConstructor {
    List,
    Map,
    Set,
    Option,
}

impl TypeConstructor {
    fn from_name(name: &str) -> Option<Self> {
        match name {
            "List" => Some(Self::List),
            "Map" => Some(Self::Map),
            "Set" => Some(Self::Set),
            "Option" => Some(Self::Option),
            _ => None,
        }
    }

    const fn arity(self) -> usize {
        match self {
            Self::List | Self::Set | Self::Option => 1,
            Self::Map => 2,
        }
    }

    fn register(self, registry: &TypeRegistry, argument_type_ids: &[TypeId]) -> TypeId {
        match self {
            Self::List => registry.get_or_register_list(argument_type_ids[0]),
            Self::Map => registry.get_or_register_map(argument_type_ids[0], argument_type_ids[1]),
            Self::Set => registry.get_or_register_set(argument_type_ids[0]),
            Self::Option => registry.get_or_register_option(argument_type_ids[0]),
        }
    }
}

/// Read access to the types of the program being checked.
#[derive(Clone, Copy)]
pub(crate) struct TypeLookup<'registry> {
    registry: &'registry TypeRegistry,
}

impl<'registry> TypeLookup<'registry> {
    pub(crate) const fn new(registry: &'registry TypeRegistry) -> Self {
        Self { registry }
    }

    pub(crate) fn find(self, name: &str) -> Option<TypeId> {
        self.registry.find_type_id(name)
    }

    /// The type that `reference` names, which must be registered already.
    pub(crate) fn resolve(self, reference: &Spanned<TypeReference>) -> Result<TypeId, CheckError> {
        match reference.item() {
            TypeReference::Unit => Ok(TypeId::UNIT),
            TypeReference::Named(name) => self.resolve_named(name, reference.span()),
            TypeReference::Applied { constructor, arguments } => {
                let type_constructor: TypeConstructor =
                    Self::constructor_for(constructor, arguments.len(), reference.span())?;
                let mut argument_type_ids: Vec<TypeId> = Vec::new();
                for argument in arguments {
                    argument_type_ids.push(self.resolve(argument)?);
                }
                Ok(type_constructor.register(self.registry, &argument_type_ids))
            }
        }
    }

    fn resolve_named(self, name: &TypeName, span: Span) -> Result<TypeId, CheckError> {
        let name: SmolStr = format_smolstr!("{name}");
        if let Some(type_id) = self.find(&name) {
            return Ok(type_id);
        }
        // A type constructor written without its arguments.
        let kind: CheckErrorKind = match TypeConstructor::from_name(&name) {
            Some(type_constructor) => CheckErrorKind::TypeArgumentCount {
                type_constructor: name,
                expected: type_constructor.arity(),
                found: 0,
            },
            None => CheckErrorKind::UnknownType(name),
        };
        Err(CheckError::new(kind, span))
    }

    /// The built-in type constructor that `name` refers to, if it is applied to `argument_count` types.
    fn constructor_for(name: &TypeName, argument_count: usize, span: Span) -> Result<TypeConstructor, CheckError> {
        let name: SmolStr = format_smolstr!("{name}");
        let Some(type_constructor) = TypeConstructor::from_name(&name) else {
            return Err(CheckError::new(CheckErrorKind::UnknownType(name), span));
        };
        if type_constructor.arity() == argument_count {
            return Ok(type_constructor);
        }
        let kind: CheckErrorKind = CheckErrorKind::TypeArgumentCount {
            type_constructor: name,
            expected: type_constructor.arity(),
            found: argument_count,
        };
        Err(CheckError::new(kind, span))
    }

    /// The type that the application of the type constructor `name` to `argument_type_ids` stands for. Used when the
    /// arguments have already been resolved, which `TypeDeclarations` has to do itself.
    pub(crate) fn resolve_applied(
        self,
        name: &TypeName,
        argument_type_ids: &[TypeId],
        span: Span,
    ) -> Result<TypeId, CheckError> {
        let type_constructor: TypeConstructor = Self::constructor_for(name, argument_type_ids.len(), span)?;
        Ok(type_constructor.register(self.registry, argument_type_ids))
    }

    pub(crate) fn list_of(self, element_type_id: TypeId) -> TypeId {
        self.registry.get_or_register_list(element_type_id)
    }

    pub(crate) fn option_of(self, element_type_id: TypeId) -> TypeId {
        self.registry.get_or_register_option(element_type_id)
    }

    /// The kind of a type that comes from this registry.
    pub(crate) fn kind_of(self, type_id: TypeId) -> Arc<TypeKind> {
        self.registry
            .get_kind(type_id)
            .expect("type identifiers handed out by the checker are registered")
    }

    /// Whether a host function can take or return the type `type_id`: a primitive type, or a new-type of one. The VM
    /// cannot yet check the contents of structs, enums, and collections.
    pub(crate) fn is_host_type(self, type_id: TypeId) -> bool {
        match &*self.kind_of(type_id) {
            TypeKind::Primitive(_) => true,
            TypeKind::NewType(definition) => self.is_host_type(definition.wrapped_type_id()),
            _ => false,
        }
    }

    /// How source text writes a type that comes from this registry.
    pub(crate) fn name_of(self, type_id: TypeId) -> SmolStr {
        self.registry
            .type_name(type_id)
            .expect("type identifiers handed out by the checker are registered")
    }

    pub(crate) fn mismatch(self, expected: TypeId, found: TypeId) -> CheckErrorKind {
        CheckErrorKind::TypeMismatch {
            expected: self.name_of(expected),
            found: self.name_of(found),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TypeLookup;
    use crate::error::{CheckError, CheckErrorKind};
    use crate::test_support::type_reference;
    use carbide_types::{PrimitiveType, StructDef, TypeId, TypeKind, TypeRegistry};
    use smol_str::SmolStr;

    #[test]
    fn test_resolve_unit_and_named_types() {
        let registry: TypeRegistry = TypeRegistry::new();
        let lookup: TypeLookup = TypeLookup::new(&registry);
        assert_eq!(lookup.resolve(&type_reference("()")), Ok(TypeId::UNIT));
        assert_eq!(lookup.resolve(&type_reference("Float64")), Ok(TypeId::F64));
    }

    #[test]
    fn test_resolve_unknown_type() {
        let registry: TypeRegistry = TypeRegistry::new();
        let lookup: TypeLookup = TypeLookup::new(&registry);
        let error: CheckError = lookup.resolve(&type_reference("Missing")).unwrap_err();
        assert_eq!(error.kind(), &CheckErrorKind::UnknownType(SmolStr::new("Missing")));
    }

    #[test]
    fn test_kind_name_and_mismatch() {
        let registry: TypeRegistry = TypeRegistry::new();
        let point: TypeId = registry.register_struct(StructDef::new("Point", Vec::new())).unwrap();
        let lookup: TypeLookup = TypeLookup::new(&registry);
        assert_eq!(lookup.find("Point"), Some(point));
        assert_eq!(lookup.find("Missing"), None);
        assert_eq!(*lookup.kind_of(TypeId::BOOL), TypeKind::Primitive(PrimitiveType::Bool));
        assert_eq!(lookup.name_of(point), "Point");
        assert_eq!(
            lookup.mismatch(TypeId::BOOL, point),
            CheckErrorKind::TypeMismatch {
                expected: SmolStr::new("Bool"),
                found: SmolStr::new("Point"),
            }
        );
    }

    #[test]
    fn test_resolve_applied_types() {
        let registry: TypeRegistry = TypeRegistry::new();
        let lookup: TypeLookup = TypeLookup::new(&registry);
        let list: TypeId = registry.get_or_register_list(TypeId::I32);
        let map: TypeId = registry.get_or_register_map(TypeId::STRING, list);
        let set: TypeId = registry.get_or_register_set(TypeId::CHAR);
        let option: TypeId = registry.get_or_register_option(set);
        assert_eq!(lookup.resolve(&type_reference("(List Int32)")), Ok(list));
        assert_eq!(lookup.resolve(&type_reference("(Map String (List Int32))")), Ok(map));
        assert_eq!(lookup.resolve(&type_reference("(Option (Set Char))")), Ok(option));
        assert_eq!(lookup.resolve(&type_reference("(Set Char)")), Ok(set));
    }

    #[test]
    fn test_resolve_rejects_wrong_type_arguments() {
        let registry: TypeRegistry = TypeRegistry::new();
        let lookup: TypeLookup = TypeLookup::new(&registry);
        let count = |type_constructor: &str, expected: usize, found: usize| CheckErrorKind::TypeArgumentCount {
            type_constructor: SmolStr::new(type_constructor),
            expected,
            found,
        };
        for (text, expected) in [
            ("List", count("List", 1, 0)),
            ("Map", count("Map", 2, 0)),
            ("(Set Int32 Int32)", count("Set", 1, 2)),
            ("(Option Int32 Int32 Int32)", count("Option", 1, 3)),
            ("(Map Int32)", count("Map", 2, 1)),
            ("(Vector Int32)", CheckErrorKind::UnknownType(SmolStr::new("Vector"))),
            ("(List Missing)", CheckErrorKind::UnknownType(SmolStr::new("Missing"))),
        ] {
            assert_eq!(
                lookup.resolve(&type_reference(text)).unwrap_err().kind(),
                &expected,
                "{text}"
            );
        }
    }
}

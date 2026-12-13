use crate::error::{CheckError, CheckErrorKind};
use carbide_parser::{Spanned, TypeReference};
use carbide_types::{TypeId, TypeKind, TypeRegistry};
use smol_str::{format_smolstr, SmolStr};
use std::sync::Arc;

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
            TypeReference::Named(name) => {
                let name: SmolStr = format_smolstr!("{name}");
                self.find(&name)
                    .ok_or_else(|| CheckError::new(CheckErrorKind::UnknownType(name.clone()), reference.span()))
            }
        }
    }

    /// The kind of a type that comes from this registry.
    pub(crate) fn kind_of(self, type_id: TypeId) -> Arc<TypeKind> {
        self.registry
            .get_kind(type_id)
            .expect("type identifiers handed out by the checker are registered")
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
}

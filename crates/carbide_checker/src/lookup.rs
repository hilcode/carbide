use crate::error::{CheckError, CheckErrorKind};
use carbide_parser::{Span, Spanned};
use carbide_types::{TypeId, TypeKind, TypeName, TypeRegistry};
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

    pub(crate) fn find(self, type_name: &TypeName) -> Option<TypeId> {
        self.registry.find_type_id(type_name)
    }

    /// The type that `type_name` names, which must be registered already.
    pub(crate) fn resolve(self, type_name: &Spanned<TypeName>) -> Result<TypeId, CheckError> {
        self.find(type_name.item())
            .ok_or_else(|| CheckErrorKind::UnknownType(type_name.item().clone()).at(type_name.span()))
    }

    pub(crate) fn kind_of(self, type_id: TypeId) -> Arc<TypeKind> {
        self.registry.get_kind(type_id)
    }

    pub(crate) fn name_of(self, type_id: TypeId) -> TypeName {
        self.kind_of(type_id).name()
    }

    /// Fails unless the type `found` at `span` is the expected one.
    pub(crate) fn expect_type(self, found: TypeId, expected: TypeId, span: Span) -> Result<(), CheckError> {
        if found == expected {
            Ok(())
        } else {
            let kind: CheckErrorKind = CheckErrorKind::TypeMismatch {
                expected: self.name_of(expected),
                found: self.name_of(found),
            };
            Err(kind.at(span))
        }
    }
}

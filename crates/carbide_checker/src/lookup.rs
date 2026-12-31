use crate::error::{CheckError, CheckErrorKind};
use carbide_parser::{TypeExpression, TypeExpressionNode};
use carbide_types::{Arity, Span, TypeConstructor, TypeId, TypeKind, TypeName, TypeRegistry, TypeSpelling};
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

    /// The type that `expression` writes, whose parts must be registered already. Types made by a type constructor are
    /// registered here.
    pub(crate) fn resolve(self, expression: &TypeExpression) -> Result<TypeId, CheckError> {
        // The types of the nodes that have no parent yet. Children come before parents, so nothing recurses.
        let mut type_ids: Vec<TypeId> = Vec::new();
        for node in expression.nodes() {
            let node: TypeExpressionNode<'_> = node;
            let arguments: Vec<TypeId> = type_ids.split_off(type_ids.len() - node.children().len());
            let type_id: TypeId = self
                .apply(node.kind(), &arguments)
                .map_err(|kind: CheckErrorKind| kind.at(node.span()))?;
            type_ids.push(type_id);
        }
        Ok(type_ids.pop().expect("a type has a root"))
    }

    /// The type that `type_name` names when applied to `arguments`, of which a named type takes none.
    fn apply(self, type_name: &TypeName, arguments: &[TypeId]) -> Result<TypeId, CheckErrorKind> {
        let Some(type_constructor): Option<TypeConstructor> = TypeConstructor::from_name(type_name) else {
            let type_id: TypeId = self
                .find(type_name)
                .ok_or_else(|| CheckErrorKind::UnknownType(type_name.clone()))?;
            return if arguments.is_empty() {
                Ok(type_id)
            } else {
                Err(CheckErrorKind::NotATypeConstructor(type_name.clone()))
            };
        };
        match (type_constructor, arguments) {
            (TypeConstructor::List, &[element]) => Ok(self.list_of(element)),
            (TypeConstructor::Set, &[element]) => Ok(self.set_of(element)),
            (TypeConstructor::Option, &[element]) => Ok(self.option_of(element)),
            (TypeConstructor::Map, &[key, value]) => Ok(self.map_of(key, value)),
            _ => Err(CheckErrorKind::TypeArgumentCount {
                type_constructor,
                expected: type_constructor.arity(),
                found: Arity::of(arguments.len()),
            }),
        }
    }

    pub(crate) fn list_of(self, element_type_id: TypeId) -> TypeId {
        self.registry.list_of(element_type_id)
    }

    fn set_of(self, element_type_id: TypeId) -> TypeId {
        self.registry.set_of(element_type_id)
    }

    fn map_of(self, key_type_id: TypeId, value_type_id: TypeId) -> TypeId {
        self.registry.map_of(key_type_id, value_type_id)
    }

    pub(crate) fn option_of(self, element_type_id: TypeId) -> TypeId {
        self.registry.option_of(element_type_id)
    }

    pub(crate) fn kind_of(self, type_id: TypeId) -> Arc<TypeKind> {
        self.registry.get_kind(type_id)
    }

    /// How source text writes the type.
    pub(crate) fn spell(self, type_id: TypeId) -> TypeSpelling {
        TypeSpelling::of(type_id, |part: TypeId| self.kind_of(part))
    }

    /// Fails unless the type `found` at `span` is the expected one.
    pub(crate) fn expect_type(self, found: TypeId, expected: TypeId, span: Span) -> Result<(), CheckError> {
        if found == expected {
            Ok(())
        } else {
            let kind: CheckErrorKind = CheckErrorKind::TypeMismatch {
                expected: self.spell(expected),
                found: self.spell(found),
            };
            Err(kind.at(span))
        }
    }
}

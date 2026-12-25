use crate::kind::TypeKind;
use std::ops::Index;
use std::sync::Arc;

/// Identifies a type. The primitive types have the constants defined next to `PrimitiveType`; every other
/// `TypeId` comes from the `TypeRegistry`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypeId(u32);

impl TypeId {
    #[must_use]
    pub(crate) const fn new(value: u32) -> Self {
        Self(value)
    }
}

/// Types indexed by `TypeId`. It is what hands out new `TypeId`s: each is the position of its type.
#[derive(Default)]
pub(crate) struct TypeTable {
    kinds: Vec<Arc<TypeKind>>,
}

impl TypeTable {
    /// Adds a type and gives the `TypeId` that now identifies it.
    #[must_use]
    pub(crate) fn push(&mut self, type_kind: TypeKind) -> TypeId {
        let type_id: TypeId = TypeId(u32::try_from(self.kinds.len()).expect("there are fewer than 2^32 types"));
        self.kinds.push(Arc::new(type_kind));
        type_id
    }
}

impl Index<TypeId> for TypeTable {
    type Output = Arc<TypeKind>;

    fn index(&self, type_id: TypeId) -> &Arc<TypeKind> {
        &self.kinds[type_id.0 as usize]
    }
}

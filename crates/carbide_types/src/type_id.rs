use crate::kind::PrimitiveType;

/// Identifies a type. The primitive types have the constants defined next to `PrimitiveType`; every other
/// `TypeId` comes from the `TypeRegistry`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TypeId(u32);

impl TypeId {
    /// The first number after those of the primitive types.
    pub(crate) const FIRST_DYNAMIC: u32 = PrimitiveType::ALL.len() as u32;

    pub(crate) const fn new(value: u32) -> Self {
        Self(value)
    }
}

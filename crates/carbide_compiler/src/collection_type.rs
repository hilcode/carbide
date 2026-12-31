//! What the compiler needs to know of the types of collections.

use carbide_types::{TypeId, TypeKind};
use carbide_vm::{SharedList, SharedMap, SharedSet, Value};

/// A type that the checker has made sure is one of a collection.
pub(crate) struct CollectionType;

impl CollectionType {
    /// The empty collection of the type `kind`.
    pub(crate) fn empty(kind: &TypeKind) -> Value {
        match kind {
            TypeKind::List(_) => Value::List(SharedList::default()),
            TypeKind::Map(..) => Value::Map(SharedMap::default()),
            TypeKind::Set(_) => Value::Set(SharedSet::default()),
            _ => panic!("the checker only makes empty values of collection types"),
        }
    }

    /// The type of the elements of the list type `kind`.
    pub(crate) fn list_element(kind: &TypeKind) -> TypeId {
        match kind {
            &TypeKind::List(element_type_id) => element_type_id,
            _ => panic!("the checker only maps over lists"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CollectionType;
    use carbide_types::{TypeId, TypeKind};
    use carbide_vm::{SharedList, SharedMap, SharedSet, Value};

    #[test]
    fn test_each_collection_type_has_an_empty_value() {
        for (kind, empty) in [
            (TypeKind::List(TypeId::I32), Value::List(SharedList::default())),
            (
                TypeKind::Map(TypeId::I32, TypeId::CHAR),
                Value::Map(SharedMap::default()),
            ),
            (TypeKind::Set(TypeId::I32), Value::Set(SharedSet::default())),
        ] {
            assert_eq!(CollectionType::empty(&kind), empty);
        }
    }

    #[test]
    fn test_the_element_type_of_a_list_type() {
        assert_eq!(
            CollectionType::list_element(&TypeKind::List(TypeId::CHAR)),
            TypeId::CHAR
        );
    }

    #[test]
    #[should_panic(expected = "empty values of collection types")]
    fn test_other_types_have_no_empty_value() {
        let _ = CollectionType::empty(&TypeKind::Option(TypeId::I32));
    }

    #[test]
    #[should_panic(expected = "only maps over lists")]
    fn test_other_types_have_no_list_element() {
        let _ = CollectionType::list_element(&TypeKind::Set(TypeId::I32));
    }
}

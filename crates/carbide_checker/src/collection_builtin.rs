use crate::type_lookup::TypeLookup;
use carbide_ast::{CollectionOperation, HigherOrder};
use carbide_types::{TypeId, TypeKind};
use std::sync::Arc;

/// The typing rules of the built-in operations on collections. They work across element types, so each use is
/// instantiated to the ground types of its operands.
pub(crate) struct CollectionBuiltins;

impl CollectionBuiltins {
    /// The type that `operation` gives for operands of the types `operand_type_ids`, or what it needs instead.
    pub(crate) fn result_type(
        lookup: TypeLookup<'_>,
        operation: CollectionOperation,
        operand_type_ids: &[TypeId],
    ) -> Result<TypeId, &'static str> {
        let kinds: Vec<Arc<TypeKind>> = operand_type_ids
            .iter()
            .map(|&type_id: &TypeId| lookup.kind_of(type_id))
            .collect();
        let kind_references: Vec<&TypeKind> = kinds.iter().map(|kind: &Arc<TypeKind>| &**kind).collect();
        Self::accepted_result_type(lookup, operation, operand_type_ids, &kind_references)
            .ok_or_else(|| Self::requirement(operation))
    }

    /// The types of the arguments that `map` or `fold` gives its function, or `None` if the collection is not one that
    /// the operation works on. A function given to `fold` also takes the accumulated value, of type
    /// `accumulator_type_id`, and one given to `fold` over a map takes the key and the value.
    pub(crate) fn function_parameter_types(
        lookup: TypeLookup<'_>,
        higher_order: HigherOrder,
        accumulator_type_id: Option<TypeId>,
        collection_type_id: TypeId,
    ) -> Option<Vec<TypeId>> {
        let accumulator: Vec<TypeId> = accumulator_type_id.into_iter().collect();
        match (higher_order, &*lookup.kind_of(collection_type_id)) {
            (HigherOrder::Map | HigherOrder::Fold, TypeKind::List(element))
            | (HigherOrder::Fold, TypeKind::Set(element)) => Some([accumulator, vec![*element]].concat()),
            (HigherOrder::Fold, TypeKind::Map(key, value)) => Some([accumulator, vec![*key, *value]].concat()),
            _ => None,
        }
    }

    fn requirement(operation: CollectionOperation) -> &'static str {
        match operation {
            CollectionOperation::List => "one or more elements of the same type",
            CollectionOperation::Size => "one `List`, `Map`, or `Set`",
            CollectionOperation::Get => "a `List` and a `Word64` index, or a `Map` and a key of its key type",
            CollectionOperation::First | CollectionOperation::Last => "one `List`",
            CollectionOperation::Append | CollectionOperation::Prepend => "a `List` and an element of its element type",
            CollectionOperation::Concat => "two `List`s of the same type",
            CollectionOperation::Insert => {
                "a `Map`, a key, and a value of its types, or a `Set` and an element of its element type"
            }
            CollectionOperation::Remove | CollectionOperation::Contains => {
                "a `Map` and a key of its key type, or a `Set` and an element of its element type"
            }
        }
    }

    fn accepted_result_type(
        lookup: TypeLookup<'_>,
        operation: CollectionOperation,
        operands: &[TypeId],
        kinds: &[&TypeKind],
    ) -> Option<TypeId> {
        match (operation, kinds) {
            (CollectionOperation::List, [_, ..]) => operands
                .iter()
                .all(|&type_id: &TypeId| type_id == operands[0])
                .then(|| lookup.list_of(operands[0])),
            (CollectionOperation::Size, [TypeKind::List(_) | TypeKind::Map(..) | TypeKind::Set(_)]) => {
                Some(TypeId::U64)
            }
            (CollectionOperation::Get, [TypeKind::List(element), _]) => {
                (operands[1] == TypeId::U64).then(|| lookup.option_of(*element))
            }
            (CollectionOperation::Get, [TypeKind::Map(key, value), _]) => {
                (operands[1] == *key).then(|| lookup.option_of(*value))
            }
            (CollectionOperation::First | CollectionOperation::Last, [TypeKind::List(element)]) => {
                Some(lookup.option_of(*element))
            }
            (CollectionOperation::Append | CollectionOperation::Prepend, [TypeKind::List(element), _]) => {
                (operands[1] == *element).then_some(operands[0])
            }
            (CollectionOperation::Concat, [TypeKind::List(_), TypeKind::List(_)]) => {
                (operands[0] == operands[1]).then_some(operands[0])
            }
            (CollectionOperation::Insert, [TypeKind::Map(key, value), _, _]) => {
                (operands[1] == *key && operands[2] == *value).then_some(operands[0])
            }
            (CollectionOperation::Insert, [TypeKind::Set(element), _]) => {
                (operands[1] == *element).then_some(operands[0])
            }
            (CollectionOperation::Remove, [TypeKind::Map(key, _), _]) => (operands[1] == *key).then_some(operands[0]),
            (CollectionOperation::Remove, [TypeKind::Set(element), _]) => {
                (operands[1] == *element).then_some(operands[0])
            }
            (CollectionOperation::Contains, [TypeKind::Map(key, _), _]) => {
                (operands[1] == *key).then_some(TypeId::BOOL)
            }
            (CollectionOperation::Contains, [TypeKind::Set(element), _]) => {
                (operands[1] == *element).then_some(TypeId::BOOL)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::CollectionBuiltins;
    use crate::test_support::TypeFixture;
    use crate::type_lookup::TypeLookup;
    use carbide_ast::{CollectionOperation, HigherOrder};
    use carbide_types::{TypeId, TypeRegistry};

    struct Types {
        fixture: TypeFixture,
        floats: TypeId,
        strings: TypeId,
        map: TypeId,
        set: TypeId,
    }

    fn types() -> Types {
        let fixture: TypeFixture = TypeFixture::new("");
        let registry: &TypeRegistry = fixture.registry();
        let floats: TypeId = registry.get_or_register_list(TypeId::F64);
        let strings: TypeId = registry.get_or_register_list(TypeId::STRING);
        let map: TypeId = registry.get_or_register_map(TypeId::STRING, TypeId::F64);
        let set: TypeId = registry.get_or_register_set(TypeId::CHAR);
        Types {
            fixture,
            floats,
            strings,
            map,
            set,
        }
    }

    fn result(types: &Types, operation: CollectionOperation, operands: &[TypeId]) -> Result<TypeId, &'static str> {
        CollectionBuiltins::result_type(types.fixture.lookup(), operation, operands)
    }

    fn option_of(types: &Types, element: TypeId) -> TypeId {
        types.fixture.registry().get_or_register_option(element)
    }

    #[test]
    fn test_list_literals_have_one_or_many_elements_of_one_type() {
        let types: Types = types();
        assert_eq!(
            result(&types, CollectionOperation::List, &[TypeId::F64]),
            Ok(types.floats)
        );
        assert_eq!(
            result(
                &types,
                CollectionOperation::List,
                &[TypeId::F64, TypeId::F64, TypeId::F64]
            ),
            Ok(types.floats)
        );
        let requirement: &str = "one or more elements of the same type";
        assert_eq!(result(&types, CollectionOperation::List, &[]), Err(requirement));
        assert_eq!(
            result(&types, CollectionOperation::List, &[TypeId::F64, TypeId::F32]),
            Err(requirement)
        );
    }

    #[test]
    fn test_size_accepts_every_collection() {
        let types: Types = types();
        for collection in [types.floats, types.map, types.set] {
            assert_eq!(
                result(&types, CollectionOperation::Size, &[collection]),
                Ok(TypeId::U64)
            );
        }
        assert!(result(&types, CollectionOperation::Size, &[TypeId::F64]).is_err());
        assert!(result(&types, CollectionOperation::Size, &[]).is_err());
        assert!(result(&types, CollectionOperation::Size, &[types.set, types.set]).is_err());
    }

    #[test]
    fn test_get_by_index_and_by_key() {
        let types: Types = types();
        let found_float: TypeId = option_of(&types, TypeId::F64);
        assert_eq!(
            result(&types, CollectionOperation::Get, &[types.floats, TypeId::U64]),
            Ok(found_float)
        );
        assert!(result(&types, CollectionOperation::Get, &[types.floats, TypeId::I32]).is_err());
        assert_eq!(
            result(&types, CollectionOperation::Get, &[types.map, TypeId::STRING]),
            Ok(found_float)
        );
        assert!(result(&types, CollectionOperation::Get, &[types.map, TypeId::F64]).is_err());
        assert!(result(&types, CollectionOperation::Get, &[types.set, TypeId::CHAR]).is_err());
    }

    #[test]
    fn test_first_and_last() {
        let types: Types = types();
        for operation in [CollectionOperation::First, CollectionOperation::Last] {
            assert_eq!(
                result(&types, operation, &[types.strings]),
                Ok(option_of(&types, TypeId::STRING))
            );
            assert!(result(&types, operation, &[types.set]).is_err());
        }
    }

    #[test]
    fn test_append_prepend_and_concat() {
        let types: Types = types();
        for operation in [CollectionOperation::Append, CollectionOperation::Prepend] {
            assert_eq!(
                result(&types, operation, &[types.floats, TypeId::F64]),
                Ok(types.floats)
            );
            assert!(result(&types, operation, &[types.floats, TypeId::STRING]).is_err());
        }
        assert_eq!(
            result(&types, CollectionOperation::Concat, &[types.floats, types.floats]),
            Ok(types.floats)
        );
        assert!(result(&types, CollectionOperation::Concat, &[types.floats, types.strings]).is_err());
        assert!(result(&types, CollectionOperation::Concat, &[types.set, types.set]).is_err());
    }

    #[test]
    fn test_insert_remove_and_contains() {
        let types: Types = types();
        assert_eq!(
            result(
                &types,
                CollectionOperation::Insert,
                &[types.map, TypeId::STRING, TypeId::F64]
            ),
            Ok(types.map)
        );
        assert!(result(
            &types,
            CollectionOperation::Insert,
            &[types.map, TypeId::STRING, TypeId::I32]
        )
        .is_err());
        assert!(result(&types, CollectionOperation::Insert, &[types.map, TypeId::STRING]).is_err());
        assert_eq!(
            result(&types, CollectionOperation::Insert, &[types.set, TypeId::CHAR]),
            Ok(types.set)
        );
        assert!(result(&types, CollectionOperation::Insert, &[types.set, TypeId::F64]).is_err());
        assert_eq!(
            result(&types, CollectionOperation::Remove, &[types.map, TypeId::STRING]),
            Ok(types.map)
        );
        assert_eq!(
            result(&types, CollectionOperation::Remove, &[types.set, TypeId::CHAR]),
            Ok(types.set)
        );
        assert!(result(&types, CollectionOperation::Remove, &[types.floats, TypeId::F64]).is_err());
        assert_eq!(
            result(&types, CollectionOperation::Contains, &[types.map, TypeId::STRING]),
            Ok(TypeId::BOOL)
        );
        assert_eq!(
            result(&types, CollectionOperation::Contains, &[types.set, TypeId::CHAR]),
            Ok(TypeId::BOOL)
        );
        assert!(result(&types, CollectionOperation::Contains, &[types.set, TypeId::STRING]).is_err());
    }

    #[test]
    fn test_parameters_of_the_function_of_map_and_fold() {
        let types: Types = types();
        let lookup: TypeLookup = types.fixture.lookup();
        let parameters = |higher_order: HigherOrder, accumulator: Option<TypeId>, collection: TypeId| {
            CollectionBuiltins::function_parameter_types(lookup, higher_order, accumulator, collection)
        };
        assert_eq!(
            parameters(HigherOrder::Map, None, types.floats),
            Some(vec![TypeId::F64])
        );
        assert_eq!(parameters(HigherOrder::Map, None, types.set), None);
        assert_eq!(parameters(HigherOrder::Map, None, types.map), None);
        assert_eq!(
            parameters(HigherOrder::Fold, Some(TypeId::I32), types.floats),
            Some(vec![TypeId::I32, TypeId::F64])
        );
        assert_eq!(
            parameters(HigherOrder::Fold, Some(TypeId::I32), types.set),
            Some(vec![TypeId::I32, TypeId::CHAR])
        );
        assert_eq!(
            parameters(HigherOrder::Fold, Some(TypeId::I32), types.map),
            Some(vec![TypeId::I32, TypeId::STRING, TypeId::F64])
        );
        assert_eq!(parameters(HigherOrder::Fold, Some(TypeId::I32), TypeId::F64), None);
    }
}

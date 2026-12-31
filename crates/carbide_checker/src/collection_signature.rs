use crate::lookup::TypeLookup;
use carbide_types::{CollectionFunction, TypeId, TypeKind};
use std::sync::Arc;

/// How the checker types a call of a built-in function on collections. These work across element types, so each call
/// is instantiated to the types of its operands.
pub(crate) struct CollectionSignature;

impl CollectionSignature {
    /// The operands that `function` requires.
    pub(crate) const fn describe_operands(function: CollectionFunction) -> &'static str {
        match function {
            CollectionFunction::ListSize | CollectionFunction::ListFirst | CollectionFunction::ListLast => "one `List`",
            CollectionFunction::ListGet => "a `List` and a `Word64` index",
            CollectionFunction::ListAppend | CollectionFunction::ListPrepend => {
                "a `List` and an element of its element type"
            }
            CollectionFunction::ListConcat => "two `List`s of the same type",
            CollectionFunction::MapSize => "one `Map`",
            CollectionFunction::MapInsert => "a `Map`, a key, and a value of its types",
            CollectionFunction::MapGet | CollectionFunction::MapRemove | CollectionFunction::MapContains => {
                "a `Map` and a key of its key type"
            }
            CollectionFunction::SetSize => "one `Set`",
            CollectionFunction::SetInsert | CollectionFunction::SetRemove | CollectionFunction::SetContains => {
                "a `Set` and an element of its element type"
            }
        }
    }

    /// The type that `function` gives for operands of the types `operand_type_ids`, or `None` if it does not take them.
    ///
    /// # Panics
    ///
    /// If there are no operands. Every function on collections takes a collection, and the number of arguments is
    /// checked before their types are.
    pub(crate) fn result_type_of(
        function: CollectionFunction,
        operand_type_ids: &[TypeId],
        lookup: TypeLookup<'_>,
    ) -> Option<TypeId> {
        let (&collection, operands): (&TypeId, &[TypeId]) = operand_type_ids
            .split_first()
            .expect("every function on collections takes a collection");
        let kind: Arc<TypeKind> = lookup.kind_of(collection);
        match (function, &*kind, operands) {
            (CollectionFunction::ListSize, TypeKind::List(_), [])
            | (CollectionFunction::MapSize, TypeKind::Map(..), [])
            | (CollectionFunction::SetSize, TypeKind::Set(_), []) => Some(TypeId::U64),
            (CollectionFunction::ListGet, &TypeKind::List(element), &[TypeId::U64]) => Some(lookup.option_of(element)),
            (CollectionFunction::MapGet, &TypeKind::Map(key, value), &[found]) => {
                (found == key).then(|| lookup.option_of(value))
            }
            (CollectionFunction::ListFirst | CollectionFunction::ListLast, &TypeKind::List(element), []) => {
                Some(lookup.option_of(element))
            }
            (CollectionFunction::ListAppend | CollectionFunction::ListPrepend, &TypeKind::List(element), &[found])
            | (CollectionFunction::SetInsert | CollectionFunction::SetRemove, &TypeKind::Set(element), &[found]) => {
                (found == element).then_some(collection)
            }
            (CollectionFunction::ListConcat, TypeKind::List(_), &[found]) => {
                (found == collection).then_some(collection)
            }
            (CollectionFunction::MapInsert, &TypeKind::Map(key, value), &[found_key, found_value]) => {
                (found_key == key && found_value == value).then_some(collection)
            }
            (CollectionFunction::MapRemove, &TypeKind::Map(key, _), &[found]) => (found == key).then_some(collection),
            (CollectionFunction::SetContains, &TypeKind::Set(key), &[found])
            | (CollectionFunction::MapContains, &TypeKind::Map(key, _), &[found]) => {
                (found == key).then_some(TypeId::BOOL)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::checker::Checker;
    use carbide_types::CollectionFunction;

    /// The declarations of parameters of each kind of collection.
    const PARAMETERS: &str = "(xs (List Int32)) (m (Map Char Bool)) (s (Set Char)) (i Word64) (c Char)";

    fn program(return_type: &str, body: &str) -> String {
        format!("(function f ({PARAMETERS}) {return_type} {body})")
    }

    #[test]
    fn test_each_function_has_the_type_of_its_operands() {
        for (return_type, body) in [
            ("Word64", "(List::size xs)"),
            ("Word64", "(Map::size m)"),
            ("Word64", "(Set::size s)"),
            ("(Option Int32)", "(List::get xs i)"),
            ("(Option Bool)", "(Map::get m c)"),
            ("(Option Int32)", "(List::first xs)"),
            ("(Option Int32)", "(List::last xs)"),
            ("(List Int32)", "(List::append xs 1i32)"),
            ("(List Int32)", "(List::prepend xs 1i32)"),
            ("(List Int32)", "(List::concat xs xs)"),
            ("(Map Char Bool)", "(Map::insert m c true)"),
            ("(Set Char)", "(Set::insert s c)"),
            ("(Map Char Bool)", "(Map::remove m c)"),
            ("(Set Char)", "(Set::remove s c)"),
            ("Bool", "(Map::contains m c)"),
            ("Bool", "(Set::contains s c)"),
        ] {
            Checker::accept(&program(return_type, body));
        }
    }

    #[test]
    fn test_operands_of_other_types_are_rejected() {
        for body in [
            "(List::size m)",
            "(Map::size s)",
            "(Set::size xs)",
            "(List::get xs c)",
            "(List::get m i)",
            "(Map::get m i)",
            "(Map::get xs i)",
            "(List::first s)",
            "(List::last m)",
            "(List::append xs c)",
            "(List::prepend s c)",
            "(List::concat xs (list c))",
            "(List::concat s s)",
            "(Map::insert m c c)",
            "(Map::insert m true true)",
            "(Map::insert s c true)",
            "(Set::insert s i)",
            "(Set::insert xs 1i32)",
            "(Map::remove m i)",
            "(Map::remove s c)",
            "(Set::remove s i)",
            "(Set::remove m c)",
            "(Map::contains m i)",
            "(Map::contains s c)",
            "(Set::contains m c)",
        ] {
            let message: String = Checker::reject(&program("Void", body));
            assert!(message.contains("Built-in function `"), "{body}: {message}");
        }
    }

    #[test]
    fn test_the_message_says_what_the_function_needs_and_what_it_got() {
        assert_eq!(
            Checker::reject("(function f ((m (Map Char (Set Bool)))) Void (List::first m))"),
            "1:46: Built-in function `List::first` needs one `List`, found `(Map Char (Set Bool))`"
        );
        for function in CollectionFunction::all() {
            let arguments: String = " 1i32".repeat(function.arity().added_to(0) as usize);
            let message: String = Checker::reject(&format!("(function f () Void ({function}{arguments}))"));
            assert!(message.contains(&format!("`{function}` needs ")), "{message}");
        }
    }

    #[test]
    fn test_wrong_argument_counts_are_rejected() {
        for function in CollectionFunction::all() {
            assert_eq!(
                Checker::reject(&format!("(function f () Void ({function}))")),
                format!(
                    "1:21: Wrong number of arguments for `{function}`: expected {}, found 0",
                    function.arity()
                )
            );
        }
    }
}

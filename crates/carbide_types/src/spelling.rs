use crate::kind::TypeKind;
use crate::type_id::TypeId;
use std::fmt::{Display, Formatter, Result as FmtResult};
use std::sync::Arc;

/// What remains to be written of a type, the next of it last.
enum Pending {
    Type(TypeId),
    Text(&'static str),
}

/// A type as source text writes it, such as `Point` or `(Map String (List Int32))`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeSpelling(String);

impl TypeSpelling {
    /// How the type `type_id` is written. `look_up_type` gives the type that a `TypeId` stands for.
    ///
    /// Types nest without limit, so this never recurses.
    pub fn of(type_id: TypeId, look_up_type: impl Fn(TypeId) -> Arc<TypeKind>) -> Self {
        let mut text: String = String::new();
        let mut pending: Vec<Pending> = vec![Pending::Type(type_id)];
        while let Some(next) = pending.pop() {
            let type_id: TypeId = match next {
                Pending::Text(part) => {
                    text.push_str(part);
                    continue;
                }
                Pending::Type(type_id) => type_id,
            };
            let type_kind: Arc<TypeKind> = look_up_type(type_id);
            match *type_kind {
                TypeKind::Primitive(_) | TypeKind::NewType(_) | TypeKind::Struct(_) | TypeKind::Enum(_) => {
                    let name: String = type_kind.name().expect("such a type has a name").to_string();
                    text.push_str(&name);
                }
                TypeKind::List(element) => Self::apply("(List ", &[element], &mut pending),
                TypeKind::Set(element) => Self::apply("(Set ", &[element], &mut pending),
                TypeKind::Option(element) => Self::apply("(Option ", &[element], &mut pending),
                TypeKind::Map(key, value) => Self::apply("(Map ", &[key, value], &mut pending),
            }
        }
        Self(text)
    }

    /// Leaves on `pending` a type constructor, which `opening` starts, applied to `arguments`.
    fn apply(opening: &'static str, arguments: &[TypeId], pending: &mut Vec<Pending>) {
        pending.push(Pending::Text(")"));
        for (position, &argument) in arguments.iter().enumerate().rev() {
            pending.push(Pending::Type(argument));
            if position > 0 {
                pending.push(Pending::Text(" "));
            }
        }
        pending.push(Pending::Text(opening));
    }
}

impl Display for TypeSpelling {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::TypeSpelling;
    use crate::registry::TypeRegistry;
    use crate::type_id::TypeId;

    fn spell(registry: &TypeRegistry, type_id: TypeId) -> String {
        TypeSpelling::of(type_id, |type_id: TypeId| registry.get_kind(type_id)).to_string()
    }

    #[test]
    fn test_types_are_written_as_source_text_writes_them() {
        let registry: TypeRegistry = TypeRegistry::new();
        let list: TypeId = registry.list_of(TypeId::I32);
        let set: TypeId = registry.set_of(TypeId::CHAR);
        let option: TypeId = registry.option_of(set);
        let map: TypeId = registry.map_of(list, option);
        assert_eq!(spell(&registry, TypeId::STRING), "String");
        assert_eq!(spell(&registry, map), "(Map (List Int32) (Option (Set Char)))");
    }

    #[test]
    fn test_a_deeply_nested_type_is_written_without_recursion() {
        const DEPTH: usize = 100_000;
        let registry: TypeRegistry = TypeRegistry::new();
        let type_id: TypeId = (0..DEPTH).fold(TypeId::I8, |element: TypeId, _| registry.list_of(element));
        let text: String = spell(&registry, type_id);
        assert_eq!(text.len(), "(List )".len() * DEPTH + "Int8".len());
    }
}

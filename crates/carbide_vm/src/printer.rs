use crate::value::{Elements, Value};
use carbide_types::{
    CollectionFunction, FieldDef, LiteralValue, PrimitiveType, ShownCharacter, SourceWord, TypeId, TypeKind,
    TypeSpelling, VariantDef,
};
use std::fmt::Arguments;
use std::io::{Result as IoResult, Write};
use std::sync::Arc;

/// What remains to be written, the next of it last.
enum Pending<'value> {
    Value(TypeId, &'value Value),
    Space,
    CloseParenthesis,
    /// A collection whose elements have yet to be written.
    Collection(OpenCollection<'value>),
}

/// What is left of a collection that is being written. Each element is written after a space.
struct OpenCollection<'value> {
    values: Elements<'value>,
    shape: ElementShape,
}

/// What an element of a collection is written as.
#[derive(Debug, Clone, Copy)]
enum ElementShape {
    /// An argument of `list`.
    Argument(TypeId),
    /// The element that an `insert` adds to a set, which its parenthesis follows.
    Inserted(TypeId),
    /// The key and value that an `insert` adds to a map, which its parenthesis follows.
    Entry(TypeId, TypeId),
}

/// Writes values in Carbide literal and constructor syntax.
///
/// Values carry neither type names nor variant names, and new-types are stored as the value that they wrap, so the
/// printer walks the type of a value together with the value itself. It never recurses once per level of nesting, so
/// that a deeply nested value cannot overflow the stack. It writes as it goes, because the text of a value that shares
/// its parts can be far larger than the value itself.
pub struct ValuePrinter;

impl ValuePrinter {
    /// Writes `value`, which has the type `type_id`, to `output` as source text. `look_up_type` gives the type that a
    /// `TypeId` stands for.
    ///
    /// # Errors
    ///
    /// If `output` cannot be written.
    ///
    /// # Panics
    ///
    /// The checker rules out a `value` that does not have the type `type_id`, and the printer does not check for it.
    /// Some mismatches panic, such as a primitive value of the wrong sort. Others are printed wrongly, such as a struct
    /// that lacks fields.
    pub fn print(
        look_up_type: impl Fn(TypeId) -> Arc<TypeKind>,
        type_id: TypeId,
        value: &Value,
        output: &mut dyn Write,
    ) -> IoResult<()> {
        let mut pending: Vec<Pending<'_>> = vec![Pending::Value(type_id, value)];
        while let Some(next) = pending.pop() {
            match next {
                Pending::Value(type_id, value) => {
                    Self::begin_value(&look_up_type, type_id, value, output, &mut pending)?;
                }
                Pending::Collection(collection) => Self::add_next_element(collection, output, &mut pending)?,
                Pending::Space => write!(output, " ")?,
                Pending::CloseParenthesis => write!(output, ")")?,
            }
        }
        Ok(())
    }

    /// Writes the start of `value`, and adds what follows it to `pending`.
    fn begin_value<'value>(
        look_up_type: &impl Fn(TypeId) -> Arc<TypeKind>,
        type_id: TypeId,
        value: &'value Value,
        output: &mut dyn Write,
        pending: &mut Vec<Pending<'value>>,
    ) -> IoResult<()> {
        match &*look_up_type(type_id) {
            TypeKind::Primitive(primitive_type) => Self::write_primitive(*primitive_type, value, output)?,
            TypeKind::NewType(definition) => {
                write!(output, "({} ", definition.name())?;
                pending.push(Pending::CloseParenthesis);
                pending.push(Pending::Value(definition.wrapped_type_id(), value));
            }
            TypeKind::Struct(definition) => {
                write!(output, "({}", definition.name())?;
                Self::add_parts(
                    definition.fields().iter().map(FieldDef::type_id),
                    value.parts(),
                    pending,
                );
            }
            TypeKind::Enum(definition) => {
                let variant: &VariantDef = definition.variant_at(value.variant_index());
                if variant.payload_types().is_empty() {
                    write!(output, "{}::{}", definition.name(), variant.name())?;
                } else {
                    write!(output, "({}::{}", definition.name(), variant.name())?;
                    Self::add_parts(variant.payload_types().iter().copied(), value.parts(), pending);
                }
            }
            &TypeKind::Option(element_type_id) => match value.parts().first() {
                Some(present) => {
                    write!(output, "(Option::Some ")?;
                    pending.push(Pending::CloseParenthesis);
                    pending.push(Pending::Value(element_type_id, present));
                }
                None => {
                    let element_type: TypeSpelling = TypeSpelling::of(element_type_id, look_up_type);
                    write!(output, "(Option::None {element_type})")?;
                }
            },
            &TypeKind::List(element_type_id) => {
                if value.is_empty_collection() {
                    Self::write_empty(look_up_type, type_id, output)?;
                } else {
                    write!(output, "(list")?;
                    pending.push(Pending::CloseParenthesis);
                    pending.push(Pending::Collection(OpenCollection {
                        values: value.elements(),
                        shape: ElementShape::Argument(element_type_id),
                    }));
                }
            }
            &TypeKind::Set(element_type_id) => {
                let shape: ElementShape = ElementShape::Inserted(element_type_id);
                Self::begin_insertions(
                    look_up_type,
                    type_id,
                    value,
                    CollectionFunction::SetInsert,
                    shape,
                    output,
                    pending,
                )?;
            }
            &TypeKind::Map(key_type_id, value_type_id) => {
                let shape: ElementShape = ElementShape::Entry(key_type_id, value_type_id);
                Self::begin_insertions(
                    look_up_type,
                    type_id,
                    value,
                    CollectionFunction::MapInsert,
                    shape,
                    output,
                    pending,
                )?;
            }
        }
        Ok(())
    }

    fn write_empty(
        look_up_type: &impl Fn(TypeId) -> Arc<TypeKind>,
        type_id: TypeId,
        output: &mut dyn Write,
    ) -> IoResult<()> {
        write!(output, "(empty {})", TypeSpelling::of(type_id, look_up_type))
    }

    /// Writes a set or map as the insertions into an empty one that make it. All of them open before the empty
    /// collection, so that each element can be written as it is reached.
    fn begin_insertions<'value>(
        look_up_type: &impl Fn(TypeId) -> Arc<TypeKind>,
        type_id: TypeId,
        value: &'value Value,
        insert: CollectionFunction,
        shape: ElementShape,
        output: &mut dyn Write,
        pending: &mut Vec<Pending<'value>>,
    ) -> IoResult<()> {
        for _ in 0..value.collection_length() {
            write!(output, "({insert} ")?;
        }
        Self::write_empty(look_up_type, type_id, output)?;
        pending.push(Pending::Collection(OpenCollection {
            values: value.elements(),
            shape,
        }));
        Ok(())
    }

    /// Adds the next of the elements to `pending`, if there is one, with the rest of them after it.
    fn add_next_element<'value>(
        mut collection: OpenCollection<'value>,
        output: &mut dyn Write,
        pending: &mut Vec<Pending<'value>>,
    ) -> IoResult<()> {
        let Some(first): Option<&Value> = collection.values.next() else {
            return Ok(());
        };
        write!(output, " ")?;
        match collection.shape {
            ElementShape::Argument(element_type_id) => {
                pending.push(Pending::Collection(collection));
                pending.push(Pending::Value(element_type_id, first));
            }
            ElementShape::Inserted(element_type_id) => {
                pending.push(Pending::Collection(collection));
                pending.push(Pending::CloseParenthesis);
                pending.push(Pending::Value(element_type_id, first));
            }
            ElementShape::Entry(key_type_id, value_type_id) => {
                let second: &Value = collection.values.next().expect("every key of a map has a value");
                pending.push(Pending::Collection(collection));
                pending.push(Pending::CloseParenthesis);
                pending.push(Pending::Value(value_type_id, second));
                pending.push(Pending::Space);
                pending.push(Pending::Value(key_type_id, first));
            }
        }
        Ok(())
    }

    /// Adds the arguments of a constructor, each after a space, and the parenthesis that closes it.
    fn add_parts<'value>(
        type_ids: impl DoubleEndedIterator<Item = TypeId> + ExactSizeIterator,
        values: &'value [Value],
        pending: &mut Vec<Pending<'value>>,
    ) {
        pending.push(Pending::CloseParenthesis);
        for (type_id, value) in type_ids.zip(values).rev() {
            pending.push(Pending::Value(type_id, value));
            pending.push(Pending::Space);
        }
    }

    fn write_primitive(primitive_type: PrimitiveType, value: &Value, output: &mut dyn Write) -> IoResult<()> {
        match (primitive_type, value) {
            (PrimitiveType::Void, Value::Void) => write!(output, "()"),
            (PrimitiveType::Bool, Value::Bool(truth)) => write!(output, "{truth}"),
            (PrimitiveType::I8 | PrimitiveType::I16 | PrimitiveType::I32 | PrimitiveType::I64, Value::Int(number)) => {
                Self::write_number(format_args!("{number}"), primitive_type, output)
            }
            (PrimitiveType::I128, Value::Int128(number)) => {
                Self::write_number(format_args!("{number}"), primitive_type, output)
            }
            (PrimitiveType::U8 | PrimitiveType::U16 | PrimitiveType::U32 | PrimitiveType::U64, Value::UInt(number)) => {
                Self::write_number(format_args!("{number}"), primitive_type, output)
            }
            (PrimitiveType::U128, Value::UInt128(number)) => {
                Self::write_number(format_args!("{number}"), primitive_type, output)
            }
            // A `Float32` is stored widened to `f64`, so narrowing it loses nothing. It is printed narrowed, because
            // the `f64` needs more digits (`0.10000000149011612`) than the `Float32` does (`0.1`).
            #[allow(clippy::cast_possible_truncation)]
            (PrimitiveType::F32, Value::Float(number)) => {
                let narrowed: f32 = number.get() as f32;
                match SourceWord::non_finite_word(&LiteralValue::F32(narrowed)) {
                    Some(word) => write!(output, "{word}"),
                    None => Self::write_number(format_args!("{narrowed:?}"), primitive_type, output),
                }
            }
            (PrimitiveType::F64, Value::Float(number)) => {
                let number: f64 = number.get();
                match SourceWord::non_finite_word(&LiteralValue::F64(number)) {
                    Some(word) => write!(output, "{word}"),
                    None => Self::write_number(format_args!("{number:?}"), primitive_type, output),
                }
            }
            (PrimitiveType::Char, Value::Char(character)) => {
                write!(output, "'")?;
                Self::write_character(*character, '\'', output)?;
                write!(output, "'")
            }
            (PrimitiveType::String, Value::String(text)) => {
                write!(output, "\"")?;
                for character in text.chars() {
                    Self::write_character(character, '"', output)?;
                }
                write!(output, "\"")
            }
            (primitive_type, value) => panic!("expected a {primitive_type:?}, found {value:?}"),
        }
    }

    /// Writes the literal of a number: its `digits`, then the suffix of `number_type`.
    fn write_number(digits: Arguments<'_>, number_type: PrimitiveType, output: &mut dyn Write) -> IoResult<()> {
        let suffix: &str = number_type
            .literal_suffix()
            .expect("every number type has a literal suffix");
        write!(output, "{digits}{suffix}")
    }

    /// Writes a character of a literal that `quote` delimits, escaped if need be.
    fn write_character(character: char, quote: char, output: &mut dyn Write) -> IoResult<()> {
        if character == '\\' || character == quote {
            return write!(output, "\\{character}");
        }
        write!(output, "{}", ShownCharacter::new(character))
    }
}

#[cfg(test)]
mod tests {
    use super::ValuePrinter;
    use crate::value::{SharedMap, SharedSet, SharedValueList, Value};
    use carbide_types::{
        EnumDef, EnumName, FieldDef, FieldName, NewTypeDef, NewTypeName, StructDef, StructName, TypeId, TypeRegistry,
        VariantDef, VariantIndex, VariantName,
    };
    use smol_str::SmolStr;
    use std::cell::Cell;
    use std::io::{Error as IoError, ErrorKind, Result as IoResult, Write};

    impl ValuePrinter {
        fn print_to(registry: &TypeRegistry, type_id: TypeId, value: &Value, output: &mut dyn Write) -> IoResult<()> {
            Self::print(|type_id: TypeId| registry.get_kind(type_id), type_id, value, output)
        }

        fn print_in(registry: &TypeRegistry, type_id: TypeId, value: &Value) -> String {
            let mut printed: Vec<u8> = Vec::new();
            Self::print_to(registry, type_id, value, &mut printed).unwrap();
            String::from_utf8(printed).unwrap()
        }

        fn print_primitive(type_id: TypeId, value: &Value) -> String {
            Self::print_in(&TypeRegistry::new(), type_id, value)
        }

        fn register_struct(registry: &TypeRegistry, name: &str, fields: &[(&str, TypeId)]) -> TypeId {
            let fields: Vec<FieldDef> = fields
                .iter()
                .map(|&(name, type_id): &(&str, TypeId)| FieldDef::new(FieldName::new(name).unwrap(), type_id))
                .collect();
            let definition: StructDef = StructDef::new(StructName::new(name).unwrap(), fields).unwrap();
            registry.register_struct(definition).unwrap()
        }
    }

    #[test]
    fn test_void_booleans_and_integers() {
        assert_eq!(ValuePrinter::print_primitive(TypeId::VOID, &Value::Void), "()");
        assert_eq!(ValuePrinter::print_primitive(TypeId::BOOL, &Value::Bool(true)), "true");
        assert_eq!(ValuePrinter::print_primitive(TypeId::I8, &Value::Int(-8)), "-8i8");
        assert_eq!(ValuePrinter::print_primitive(TypeId::I16, &Value::Int(16)), "16i16");
        assert_eq!(ValuePrinter::print_primitive(TypeId::I32, &Value::Int(32)), "32i32");
        assert_eq!(ValuePrinter::print_primitive(TypeId::I64, &Value::Int(-64)), "-64i64");
        assert_eq!(
            ValuePrinter::print_primitive(TypeId::I128, &Value::Int128(-128)),
            "-128i128"
        );
        assert_eq!(ValuePrinter::print_primitive(TypeId::U8, &Value::UInt(8)), "8u8");
        assert_eq!(ValuePrinter::print_primitive(TypeId::U16, &Value::UInt(16)), "16u16");
        assert_eq!(ValuePrinter::print_primitive(TypeId::U32, &Value::UInt(32)), "32u32");
        assert_eq!(ValuePrinter::print_primitive(TypeId::U64, &Value::UInt(64)), "64u64");
        assert_eq!(
            ValuePrinter::print_primitive(TypeId::U128, &Value::UInt128(128)),
            "128u128"
        );
    }

    #[test]
    fn test_floats_have_a_suffix_and_the_digits_of_their_width() {
        assert_eq!(ValuePrinter::print_primitive(TypeId::F64, &Value::float(2.0)), "2.0f64");
        assert_eq!(
            ValuePrinter::print_primitive(TypeId::F64, &Value::float(-0.0)),
            "0.0f64"
        );
        assert_eq!(
            ValuePrinter::print_primitive(TypeId::F64, &Value::float(1e21)),
            "1e21f64"
        );
        assert_eq!(
            ValuePrinter::print_primitive(TypeId::F32, &Value::float(f64::from(0.1_f32))),
            "0.1f32"
        );
    }

    #[test]
    fn test_floats_without_digits_are_written_by_name() {
        for (type_id, name) in [(TypeId::F32, "Float32"), (TypeId::F64, "Float64")] {
            assert_eq!(
                ValuePrinter::print_primitive(type_id, &Value::float(f64::INFINITY)),
                format!("{name}_INFINITY")
            );
            assert_eq!(
                ValuePrinter::print_primitive(type_id, &Value::float(f64::NEG_INFINITY)),
                format!("-{name}_INFINITY")
            );
            assert_eq!(
                ValuePrinter::print_primitive(type_id, &Value::float(f64::NAN)),
                format!("{name}_NAN")
            );
        }
    }

    #[test]
    fn test_characters_escape_only_their_own_quote() {
        assert_eq!(ValuePrinter::print_primitive(TypeId::CHAR, &Value::Char('a')), "'a'");
        assert_eq!(ValuePrinter::print_primitive(TypeId::CHAR, &Value::Char('\'')), "'\\''");
        assert_eq!(ValuePrinter::print_primitive(TypeId::CHAR, &Value::Char('"')), "'\"'");
    }

    #[test]
    fn test_strings_of_zero_one_and_many_characters() {
        let string = |text: &str| ValuePrinter::print_primitive(TypeId::STRING, &Value::String(SmolStr::new(text)));
        assert_eq!(string(""), "\"\"");
        assert_eq!(string("'"), "\"'\"");
        assert_eq!(
            string("a\"b\\c\n\r\t\0\u{1b}\u{202e}é\u{200d}"),
            "\"a\\\"b\\\\c\\n\\r\\t\\0\\u{1b}\\u{202e}é\u{200d}\""
        );
    }

    #[test]
    #[should_panic(expected = "expected a Bool")]
    fn test_a_value_of_another_type_panics() {
        ValuePrinter::print_primitive(TypeId::BOOL, &Value::Void);
    }

    #[test]
    fn test_structs_with_zero_one_and_many_fields() {
        let registry: TypeRegistry = TypeRegistry::new();
        let empty: TypeId = ValuePrinter::register_struct(&registry, "Empty", &[]);
        let one: TypeId = ValuePrinter::register_struct(&registry, "One", &[("a", TypeId::I32)]);
        let many: TypeId =
            ValuePrinter::register_struct(&registry, "Many", &[("a", one), ("b", TypeId::BOOL), ("c", empty)]);
        assert_eq!(
            ValuePrinter::print_in(&registry, empty, &Value::structure(vec![])),
            "(Empty)"
        );
        assert_eq!(
            ValuePrinter::print_in(&registry, one, &Value::structure(vec![Value::Int(1)])),
            "(One 1i32)"
        );
        let value: Value = Value::structure(vec![
            Value::structure(vec![Value::Int(1)]),
            Value::Bool(false),
            Value::structure(vec![]),
        ]);
        assert_eq!(
            ValuePrinter::print_in(&registry, many, &value),
            "(Many (One 1i32) false (Empty))"
        );
    }

    #[test]
    fn test_variants_with_zero_one_and_many_payload_values() {
        let registry: TypeRegistry = TypeRegistry::new();
        let variant =
            |name: &str, payload_types: Vec<TypeId>| VariantDef::new(VariantName::new(name).unwrap(), payload_types);
        let definition: EnumDef = EnumDef::new(
            EnumName::new("Shape").unwrap(),
            vec![
                variant("Dot", vec![]),
                variant("Circle", vec![TypeId::F64]),
                variant("Rectangle", vec![TypeId::F64, TypeId::F64]),
            ],
        )
        .unwrap();
        let shape: TypeId = registry.register_enum(definition).unwrap();
        let printed = |position: u16, payload: Vec<Value>| {
            let value: Value = Value::Enum {
                variant_index: VariantIndex::at(position),
                payload: payload.into_iter().collect(),
            };
            ValuePrinter::print_in(&registry, shape, &value)
        };
        assert_eq!(printed(0, vec![]), "Shape::Dot");
        assert_eq!(printed(1, vec![Value::float(1.5)]), "(Shape::Circle 1.5f64)");
        assert_eq!(
            printed(2, vec![Value::float(1.0), Value::float(2.0)]),
            "(Shape::Rectangle 1.0f64 2.0f64)"
        );
    }

    #[test]
    fn test_new_types_are_written_with_their_constructors() {
        let registry: TypeRegistry = TypeRegistry::new();
        let new_type = |name: &str, wrapped: TypeId| {
            let definition: NewTypeDef = NewTypeDef::new(NewTypeName::new(name).unwrap(), wrapped);
            registry.register_new_type(definition).unwrap()
        };
        let uuid: TypeId = new_type("Uuid", TypeId::STRING);
        let user_id: TypeId = new_type("UserId", uuid);
        assert_eq!(
            ValuePrinter::print_in(&registry, user_id, &Value::String(SmolStr::new("x"))),
            "(UserId (Uuid \"x\"))"
        );
    }

    #[test]
    fn test_deeply_nested_values_are_written_without_recursion() {
        const DEPTH: usize = 100_000;
        let registry: TypeRegistry = TypeRegistry::new();
        let mut type_id: TypeId = TypeId::VOID;
        let mut value: Value = Value::Void;
        for level in 0..DEPTH {
            type_id = ValuePrinter::register_struct(&registry, &format!("Level{level}"), &[("inner", type_id)]);
            value = Value::structure(vec![value]);
        }
        let printed: String = ValuePrinter::print_in(&registry, type_id, &value);
        assert!(printed.starts_with("(Level99999 (Level99998 "));
        assert!(printed.ends_with(&format!("(){}", ")".repeat(DEPTH))));
    }

    #[test]
    fn test_a_value_is_written_as_it_is_walked() {
        let registry: TypeRegistry = TypeRegistry::new();
        let inner: TypeId = ValuePrinter::register_struct(&registry, "Inner", &[("a", TypeId::BOOL)]);
        let outer: TypeId = ValuePrinter::register_struct(&registry, "Outer", &[("a", inner), ("b", inner)]);
        let part: Value = Value::structure(vec![Value::Bool(true)]);
        let value: Value = Value::structure(vec![part.clone(), part]);
        let lookup_count: Cell<usize> = Cell::new(0);
        let written: Result<(), IoError> = ValuePrinter::print(
            |type_id: TypeId| {
                lookup_count.set(lookup_count.get() + 1);
                registry.get_kind(type_id)
            },
            outer,
            &value,
            &mut [0_u8; 0].as_mut_slice(),
        );
        assert!(written.is_err());
        // The first write fails, so nothing past the first value has been looked at.
        assert_eq!(lookup_count.get(), 1);
    }

    #[test]
    fn test_a_failure_to_write_at_any_point_is_returned() {
        let registry: TypeRegistry = TypeRegistry::new();
        let variant =
            |name: &str, payload_types: Vec<TypeId>| VariantDef::new(VariantName::new(name).unwrap(), payload_types);
        let definition: EnumDef = EnumDef::new(
            EnumName::new("Letter").unwrap(),
            vec![variant("None", vec![]), variant("One", vec![TypeId::CHAR])],
        )
        .unwrap();
        let letter: TypeId = registry.register_enum(definition).unwrap();
        let definition: NewTypeDef = NewTypeDef::new(NewTypeName::new("Text").unwrap(), TypeId::STRING);
        let text: TypeId = registry.register_new_type(definition).unwrap();
        let pair: TypeId =
            ValuePrinter::register_struct(&registry, "Pair", &[("a", letter), ("b", letter), ("c", text)]);
        let value: Value = Value::structure(vec![
            Value::Enum {
                variant_index: VariantIndex::at(0),
                payload: Vec::new().into_iter().collect(),
            },
            Value::Enum {
                variant_index: VariantIndex::at(1),
                payload: vec![Value::Char('a')].into_iter().collect(),
            },
            Value::String(SmolStr::new("bc")),
        ]);
        let complete: String = ValuePrinter::print_in(&registry, pair, &value);
        assert_eq!(complete, "(Pair Letter::None (Letter::One 'a') (Text \"bc\"))");
        for length in 0..=complete.len() {
            let mut room: Vec<u8> = vec![0; length];
            let written: Result<(), ErrorKind> = ValuePrinter::print(
                |type_id: TypeId| registry.get_kind(type_id),
                pair,
                &value,
                &mut room.as_mut_slice(),
            )
            .map_err(|error: IoError| error.kind());
            let expected: Result<(), ErrorKind> = if length == complete.len() {
                Ok(())
            } else {
                Err(ErrorKind::WriteZero)
            };
            assert_eq!(written, expected, "{length}");
        }
    }

    impl ValuePrinter {
        /// Values of every shape that a collection or `Option` is written in, with their types and how they are
        /// written.
        fn collections(registry: &TypeRegistry) -> Vec<(TypeId, Value, &'static str)> {
            let list: TypeId = registry.list_of(TypeId::I32);
            let set: TypeId = registry.set_of(TypeId::I32);
            let map: TypeId = registry.map_of(TypeId::I32, list);
            let option: TypeId = registry.option_of(set);
            let numbers = |numbers: &[i64]| Value::List(numbers.iter().copied().map(Value::Int).collect());
            let pair: TypeId = ValuePrinter::register_struct(registry, "Pair", &[("a", TypeId::I32), ("b", list)]);
            let tagged: TypeId = registry
                .register_enum(
                    EnumDef::new(
                        EnumName::new("Tagged").unwrap(),
                        vec![
                            VariantDef::new(VariantName::new("Tag").unwrap(), vec![TypeId::I32]),
                            VariantDef::new(VariantName::new("Bare").unwrap(), Vec::new()),
                        ],
                    )
                    .unwrap(),
                )
                .unwrap();
            vec![
                (
                    pair,
                    Value::structure(vec![Value::Int(1), numbers(&[])]),
                    "(Pair 1i32 (empty (List Int32)))",
                ),
                (
                    tagged,
                    Value::Enum {
                        variant_index: VariantIndex::at(0),
                        payload: [Value::Int(1)].into_iter().collect(),
                    },
                    "(Tagged::Tag 1i32)",
                ),
                (
                    tagged,
                    Value::Enum {
                        variant_index: VariantIndex::at(1),
                        payload: SharedValueList::default(),
                    },
                    "Tagged::Bare",
                ),
                (
                    registry
                        .register_new_type(NewTypeDef::new(NewTypeName::new("Id").unwrap(), TypeId::I32))
                        .unwrap(),
                    Value::Int(1),
                    "(Id 1i32)",
                ),
                (list, numbers(&[]), "(empty (List Int32))"),
                (list, numbers(&[1]), "(list 1i32)"),
                (list, numbers(&[1, 2]), "(list 1i32 2i32)"),
                (set, Value::Set(SharedSet::default()), "(empty (Set Int32))"),
                (
                    set,
                    Value::Set([Value::Int(2), Value::Int(1)].into_iter().collect()),
                    "(Set::insert (Set::insert (empty (Set Int32)) 1i32) 2i32)",
                ),
                (
                    map,
                    Value::Map(SharedMap::default()),
                    "(empty (Map Int32 (List Int32)))",
                ),
                (
                    map,
                    Value::Map(
                        [(Value::Int(2), numbers(&[3])), (Value::Int(1), numbers(&[]))]
                            .into_iter()
                            .collect(),
                    ),
                    "(Map::insert (Map::insert (empty (Map Int32 (List Int32))) 1i32 (empty (List Int32))) 2i32 (list 3i32))",
                ),
                (option, Value::none(), "(Option::None (Set Int32))"),
                (
                    option,
                    Value::some(Value::Set(SharedSet::default())),
                    "(Option::Some (empty (Set Int32)))",
                ),
            ]
        }
    }

    #[test]
    fn test_collections_and_options_are_written_as_expressions() {
        let registry: TypeRegistry = TypeRegistry::new();
        for (type_id, value, written) in ValuePrinter::collections(&registry) {
            assert_eq!(ValuePrinter::print_in(&registry, type_id, &value), written);
        }
    }

    #[test]
    fn test_a_failure_to_write_a_collection_is_passed_on() {
        let registry: TypeRegistry = TypeRegistry::new();
        for (type_id, value, written) in ValuePrinter::collections(&registry) {
            for room in 0..written.len() {
                let mut buffer: Vec<u8> = vec![0; room];
                let mut output: &mut [u8] = &mut buffer;
                let result: IoResult<()> = ValuePrinter::print_to(&registry, type_id, &value, &mut output);
                assert_eq!(result.unwrap_err().kind(), ErrorKind::WriteZero, "{written} {room}");
            }
        }
    }

    #[test]
    fn test_deeply_nested_collections_are_written_without_recursion() {
        let registry: TypeRegistry = TypeRegistry::new();
        let mut type_id: TypeId = TypeId::I32;
        let mut value: Value = Value::Int(1);
        for _ in 0..10_000 {
            type_id = registry.list_of(type_id);
            value = Value::List([value].into_iter().collect());
        }
        let written: String = ValuePrinter::print_in(&registry, type_id, &value);
        assert_eq!(written.len(), "(list ".len() * 10_000 + "1i32".len() + 10_000);
    }
}

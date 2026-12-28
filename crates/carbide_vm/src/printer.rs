use crate::value::Value;
use carbide_types::{FieldDef, LiteralValue, PrimitiveType, ShownCharacter, SourceWord, TypeId, TypeKind, VariantDef};
use std::fmt::Arguments;
use std::io::{Result as IoResult, Write};
use std::sync::Arc;

/// What remains to be written, the next of it last.
#[derive(Debug, Clone, Copy)]
enum Pending<'value> {
    Value(TypeId, &'value Value),
    Space,
    CloseParenthesis,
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
                    Self::begin_value(&look_up_type(type_id), value, output, &mut pending)?;
                }
                Pending::Space => write!(output, " ")?,
                Pending::CloseParenthesis => write!(output, ")")?,
            }
        }
        Ok(())
    }

    /// Writes the start of `value`, and adds what follows it to `pending`.
    fn begin_value<'value>(
        type_kind: &TypeKind,
        value: &'value Value,
        output: &mut dyn Write,
        pending: &mut Vec<Pending<'value>>,
    ) -> IoResult<()> {
        match type_kind {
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
                let narrowed: f32 = *number as f32;
                match SourceWord::non_finite_word(&LiteralValue::F32(narrowed)) {
                    Some(word) => write!(output, "{word}"),
                    None => Self::write_number(format_args!("{narrowed:?}"), primitive_type, output),
                }
            }
            (PrimitiveType::F64, Value::Float(number)) => {
                match SourceWord::non_finite_word(&LiteralValue::F64(*number)) {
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
    use crate::value::Value;
    use carbide_types::{
        EnumDef, EnumName, FieldDef, FieldName, NewTypeDef, NewTypeName, StructDef, StructName, TypeId, TypeRegistry,
        VariantDef, VariantIndex, VariantName,
    };
    use smol_str::SmolStr;
    use std::cell::Cell;
    use std::io::{Error as IoError, ErrorKind};

    impl ValuePrinter {
        fn print_in(registry: &TypeRegistry, type_id: TypeId, value: &Value) -> String {
            let mut printed: Vec<u8> = Vec::new();
            Self::print(
                |type_id: TypeId| registry.get_kind(type_id),
                type_id,
                value,
                &mut printed,
            )
            .unwrap();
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
        assert_eq!(ValuePrinter::print_primitive(TypeId::F64, &Value::Float(2.0)), "2.0f64");
        assert_eq!(
            ValuePrinter::print_primitive(TypeId::F64, &Value::Float(-0.0)),
            "-0.0f64"
        );
        assert_eq!(
            ValuePrinter::print_primitive(TypeId::F64, &Value::Float(1e21)),
            "1e21f64"
        );
        assert_eq!(
            ValuePrinter::print_primitive(TypeId::F32, &Value::Float(f64::from(0.1_f32))),
            "0.1f32"
        );
    }

    #[test]
    fn test_floats_without_digits_are_written_by_name() {
        for (type_id, name) in [(TypeId::F32, "Float32"), (TypeId::F64, "Float64")] {
            assert_eq!(
                ValuePrinter::print_primitive(type_id, &Value::Float(f64::INFINITY)),
                format!("{name}_INFINITY")
            );
            assert_eq!(
                ValuePrinter::print_primitive(type_id, &Value::Float(f64::NEG_INFINITY)),
                format!("-{name}_INFINITY")
            );
            assert_eq!(
                ValuePrinter::print_primitive(type_id, &Value::Float(f64::NAN)),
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
        assert_eq!(printed(1, vec![Value::Float(1.5)]), "(Shape::Circle 1.5f64)");
        assert_eq!(
            printed(2, vec![Value::Float(1.0), Value::Float(2.0)]),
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
}

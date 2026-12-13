use crate::value::Value;
use carbide_types::{
    EnumDef, NewTypeDef, PrimitiveType, StructDef, TypeId, TypeKind, TypeRegistry, VariantDef, VariantIndex,
};
use std::sync::Arc;
use thiserror::Error;

/// Why a value could not be written as source text.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PrintError {
    #[error("The type {0:?} is not known")]
    UnknownType(TypeId),
}

/// Writes values in Carbide literal and constructor syntax.
///
/// Values carry neither type names nor variant names, and new-types are stored as the value that they wrap, so the
/// printer walks the `TypeId` of the value together with the value itself.
pub struct ValuePrinter;

impl ValuePrinter {
    /// Writes `value`, which has the type `type_id` of `registry`, as source text.
    ///
    /// # Panics
    /// Panics if `value` does not have the type `type_id`, which the checker rules out.
    pub fn print(registry: &TypeRegistry, type_id: TypeId, value: &Value) -> Result<String, PrintError> {
        let kind: Arc<TypeKind> = registry.get_kind(type_id).ok_or(PrintError::UnknownType(type_id))?;
        match &*kind {
            TypeKind::Primitive(primitive_type) => Ok(Self::print_primitive(*primitive_type, value)),
            TypeKind::NewType(definition) => Self::print_new_type(registry, definition, value),
            TypeKind::Struct(definition) => Self::print_struct(registry, definition, value),
            TypeKind::Enum(definition) => Self::print_enum(registry, definition, value),
            TypeKind::List(element_type_id) => Self::print_list(registry, type_id, *element_type_id, value),
            TypeKind::Map(key_type_id, value_type_id) => {
                Self::print_map(registry, type_id, (*key_type_id, *value_type_id), value)
            }
            TypeKind::Set(element_type_id) => Self::print_set(registry, type_id, *element_type_id, value),
            TypeKind::Option(element_type_id) => Self::print_option(registry, *element_type_id, value),
        }
    }

    fn print_primitive(primitive_type: PrimitiveType, value: &Value) -> String {
        match (primitive_type, value) {
            (PrimitiveType::Unit, Value::Unit) => "()".to_owned(),
            (PrimitiveType::Bool, Value::Bool(truth)) => truth.to_string(),
            (PrimitiveType::I8, Value::Int(number)) => format!("{number}i8"),
            (PrimitiveType::I16, Value::Int(number)) => format!("{number}i16"),
            (PrimitiveType::I32, Value::Int(number)) => format!("{number}i32"),
            (PrimitiveType::I64, Value::Int(number)) => format!("{number}i64"),
            (PrimitiveType::I128, Value::Int128(number)) => format!("{number}i128"),
            (PrimitiveType::U8, Value::UInt(number)) => format!("{number}u8"),
            (PrimitiveType::U16, Value::UInt(number)) => format!("{number}u16"),
            (PrimitiveType::U32, Value::UInt(number)) => format!("{number}u32"),
            (PrimitiveType::U64, Value::UInt(number)) => format!("{number}u64"),
            (PrimitiveType::U128, Value::UInt128(number)) => format!("{number}u128"),
            // A `Float32` is stored widened to `f64`, which narrows back without loss.
            #[allow(clippy::cast_possible_truncation)]
            (PrimitiveType::F32, Value::Float(number)) => {
                Self::print_float(PrimitiveType::F32, *number, &format!("{:?}", *number as f32))
            }
            (PrimitiveType::F64, Value::Float(number)) => {
                Self::print_float(PrimitiveType::F64, *number, &format!("{number:?}"))
            }
            (PrimitiveType::Char, Value::Char(character)) => format!("'{}'", Self::escape(&character.to_string())),
            (PrimitiveType::String, Value::String(text)) => format!("\"{}\"", Self::escape(text)),
            (primitive_type, value) => panic!("expected a {}, found {value:?}", primitive_type.name()),
        }
    }

    /// Writes a float with the suffix of its type. Infinities and `NaN` are written as `Float64_INFINITY`,
    /// `-Float64_INFINITY` and `Float64_NAN`, or their `Float32` equivalents. `digits` is the shortest text that
    /// reads back as `number`, and `number` is that same value widened to `f64`.
    fn print_float(primitive_type: PrimitiveType, number: f64, digits: &str) -> String {
        let type_name: &str = primitive_type.name();
        if number.is_nan() {
            format!("{type_name}_NAN")
        } else if number.is_infinite() {
            let sign: &str = if number < 0.0 { "-" } else { "" };
            format!("{sign}{type_name}_INFINITY")
        } else {
            let suffix: &str = if primitive_type == PrimitiveType::F32 {
                "f32"
            } else {
                "f64"
            };
            format!("{digits}{suffix}")
        }
    }

    fn escape(text: &str) -> String {
        let mut escaped: String = String::with_capacity(text.len());
        for character in text.chars() {
            match character {
                '\n' => escaped.push_str("\\n"),
                '\r' => escaped.push_str("\\r"),
                '\t' => escaped.push_str("\\t"),
                '\0' => escaped.push_str("\\0"),
                '\\' => escaped.push_str("\\\\"),
                '\'' => escaped.push_str("\\'"),
                '"' => escaped.push_str("\\\""),
                control if control.is_control() => escaped.push_str(&format!("\\u{{{:x}}}", u32::from(control))),
                other => escaped.push(other),
            }
        }
        escaped
    }

    fn print_new_type(registry: &TypeRegistry, definition: &NewTypeDef, value: &Value) -> Result<String, PrintError> {
        let wrapped: String = Self::print(registry, definition.wrapped_type_id(), value)?;
        Ok(format!("({} {wrapped})", definition.name()))
    }

    fn print_struct(registry: &TypeRegistry, definition: &StructDef, value: &Value) -> Result<String, PrintError> {
        let type_ids: Vec<TypeId> = definition.fields().iter().map(|field| field.type_id()).collect();
        Self::print_constructor(registry, definition.name().as_str(), &type_ids, value.fields())
    }

    fn print_enum(registry: &TypeRegistry, definition: &EnumDef, value: &Value) -> Result<String, PrintError> {
        let variant: &VariantDef = definition
            .variant(value.variant_index())
            .expect("the checker rules out a variant that the enum does not have");
        let constructor: String = format!("{}::{}", definition.name(), variant.name());
        if variant.payload_types().is_empty() {
            return Ok(constructor);
        }
        Self::print_constructor(registry, &constructor, variant.payload_types(), value.fields())
    }

    fn type_name(registry: &TypeRegistry, type_id: TypeId) -> Result<String, PrintError> {
        registry
            .type_name(type_id)
            .map(String::from)
            .ok_or(PrintError::UnknownType(type_id))
    }

    /// `(empty Type)`, which is how a collection without elements is written.
    fn print_empty(registry: &TypeRegistry, collection_type_id: TypeId) -> Result<String, PrintError> {
        Ok(format!("(empty {})", Self::type_name(registry, collection_type_id)?))
    }

    fn print_list(
        registry: &TypeRegistry,
        list_type_id: TypeId,
        element_type_id: TypeId,
        value: &Value,
    ) -> Result<String, PrintError> {
        let Value::List(elements) = value else {
            panic!("expected a list, found {value:?}");
        };
        if elements.is_empty() {
            return Self::print_empty(registry, list_type_id);
        }
        let mut printed: String = "(list".to_owned();
        for element in elements {
            printed.push(' ');
            printed.push_str(&Self::print(registry, element_type_id, element)?);
        }
        printed.push(')');
        Ok(printed)
    }

    /// Maps and sets have no literal form, so they are written as the insertions that build them, in key order.
    fn print_set(
        registry: &TypeRegistry,
        set_type_id: TypeId,
        element_type_id: TypeId,
        value: &Value,
    ) -> Result<String, PrintError> {
        let Value::Set(elements) = value else {
            panic!("expected a set, found {value:?}");
        };
        let mut printed: String = Self::print_empty(registry, set_type_id)?;
        for element in elements {
            let element: String = Self::print(registry, element_type_id, element.value())?;
            printed = format!("(insert {printed} {element})");
        }
        Ok(printed)
    }

    fn print_map(
        registry: &TypeRegistry,
        map_type_id: TypeId,
        (key_type_id, value_type_id): (TypeId, TypeId),
        value: &Value,
    ) -> Result<String, PrintError> {
        let Value::Map(entries) = value else {
            panic!("expected a map, found {value:?}");
        };
        let mut printed: String = Self::print_empty(registry, map_type_id)?;
        for (key, entry_value) in entries {
            let key: String = Self::print(registry, key_type_id, key.value())?;
            let entry_value: String = Self::print(registry, value_type_id, entry_value)?;
            printed = format!("(insert {printed} {key} {entry_value})");
        }
        Ok(printed)
    }

    fn print_option(registry: &TypeRegistry, element_type_id: TypeId, value: &Value) -> Result<String, PrintError> {
        if value.variant_index() == VariantIndex::NONE {
            return Ok(format!(
                "(Option::None {})",
                Self::type_name(registry, element_type_id)?
            ));
        }
        Self::print_constructor(registry, "Option::Some", &[element_type_id], value.fields())
    }

    fn print_constructor(
        registry: &TypeRegistry,
        constructor: &str,
        type_ids: &[TypeId],
        values: &[Value],
    ) -> Result<String, PrintError> {
        let mut printed: String = format!("({constructor}");
        for (&type_id, value) in type_ids.iter().zip(values) {
            printed.push(' ');
            printed.push_str(&Self::print(registry, type_id, value)?);
        }
        printed.push(')');
        Ok(printed)
    }
}

#[cfg(test)]
mod tests {
    use super::{PrintError, ValuePrinter};
    use crate::ordered_value::OrderedValue;
    use crate::value::Value;
    use carbide_types::{EnumDef, FieldDef, NewTypeDef, StructDef, TypeId, TypeRegistry, VariantDef};
    use imbl::Vector;
    use smol_str::SmolStr;

    fn print(type_id: TypeId, value: &Value) -> String {
        ValuePrinter::print(&TypeRegistry::new(), type_id, value).unwrap()
    }

    fn string(text: &str) -> Value {
        Value::String(SmolStr::new(text))
    }

    #[test]
    fn test_primitives() {
        assert_eq!(print(TypeId::UNIT, &Value::Unit), "()");
        assert_eq!(print(TypeId::BOOL, &Value::Bool(true)), "true");
        assert_eq!(print(TypeId::I8, &Value::Int(-8)), "-8i8");
        assert_eq!(print(TypeId::I16, &Value::Int(16)), "16i16");
        assert_eq!(print(TypeId::I32, &Value::Int(32)), "32i32");
        assert_eq!(print(TypeId::I64, &Value::Int(-64)), "-64i64");
        assert_eq!(print(TypeId::I128, &Value::Int128(-128)), "-128i128");
        assert_eq!(print(TypeId::U8, &Value::UInt(8)), "8u8");
        assert_eq!(print(TypeId::U16, &Value::UInt(16)), "16u16");
        assert_eq!(print(TypeId::U32, &Value::UInt(32)), "32u32");
        assert_eq!(print(TypeId::U64, &Value::UInt(64)), "64u64");
        assert_eq!(print(TypeId::U128, &Value::UInt128(128)), "128u128");
    }

    #[test]
    fn test_floats_keep_their_fraction_and_suffix() {
        assert_eq!(print(TypeId::F64, &Value::Float(2.0)), "2.0f64");
        assert_eq!(print(TypeId::F64, &Value::Float(-0.5)), "-0.5f64");
        assert_eq!(print(TypeId::F64, &Value::Float(1e21)), "1e21f64");
        assert_eq!(print(TypeId::F32, &Value::Float(f64::from(0.1_f32))), "0.1f32");
    }

    #[test]
    fn test_non_finite_floats_are_written_as_named_constants() {
        assert_eq!(print(TypeId::F64, &Value::Float(f64::INFINITY)), "Float64_INFINITY");
        assert_eq!(
            print(TypeId::F64, &Value::Float(f64::NEG_INFINITY)),
            "-Float64_INFINITY"
        );
        assert_eq!(print(TypeId::F64, &Value::Float(f64::NAN)), "Float64_NAN");
        assert_eq!(print(TypeId::F32, &Value::Float(f64::INFINITY)), "Float32_INFINITY");
        assert_eq!(
            print(TypeId::F32, &Value::Float(f64::NEG_INFINITY)),
            "-Float32_INFINITY"
        );
        assert_eq!(print(TypeId::F32, &Value::Float(f64::NAN)), "Float32_NAN");
    }

    #[test]
    fn test_characters_and_strings_are_escaped() {
        assert_eq!(print(TypeId::CHAR, &Value::Char('a')), "'a'");
        assert_eq!(print(TypeId::CHAR, &Value::Char('\'')), "'\\''");
        assert_eq!(print(TypeId::STRING, &string("")), "\"\"");
        assert_eq!(
            print(TypeId::STRING, &string("a\"b\\c\n\r\t\0\u{1}é")),
            "\"a\\\"b\\\\c\\n\\r\\t\\0\\u{1}é\""
        );
    }

    #[test]
    #[should_panic(expected = "expected a Bool")]
    fn test_value_of_the_wrong_type_panics() {
        print(TypeId::BOOL, &Value::Unit);
    }

    #[test]
    fn test_structs_with_zero_one_and_many_fields() {
        let registry: TypeRegistry = TypeRegistry::new();
        let empty: TypeId = registry.register_struct(StructDef::new("Empty", vec![])).unwrap();
        let one: TypeId = registry
            .register_struct(StructDef::new("One", vec![FieldDef::new("a", TypeId::I32)]))
            .unwrap();
        let many: TypeId = registry
            .register_struct(StructDef::new(
                "Many",
                vec![FieldDef::new("a", TypeId::I32), FieldDef::new("b", TypeId::BOOL)],
            ))
            .unwrap();
        let print = |type_id: TypeId, fields: Vec<Value>| {
            ValuePrinter::print(&registry, type_id, &Value::Struct(fields.into())).unwrap()
        };
        assert_eq!(print(empty, vec![]), "(Empty)");
        assert_eq!(print(one, vec![Value::Int(1)]), "(One 1i32)");
        assert_eq!(
            print(many, vec![Value::Int(1), Value::Bool(false)]),
            "(Many 1i32 false)"
        );
    }

    #[test]
    fn test_enum_variants_with_zero_one_and_many_payload_values() {
        let registry: TypeRegistry = TypeRegistry::new();
        let definition: EnumDef = EnumDef::new(
            "Shape",
            vec![
                VariantDef::new("Dot", vec![]),
                VariantDef::new("Circle", vec![TypeId::F64]),
                VariantDef::new("Rectangle", vec![TypeId::F64, TypeId::F64]),
            ],
        );
        let shape: TypeId = registry.register_enum(definition.clone()).unwrap();
        let print = |variant_name: &str, payload: Vec<Value>| {
            let value: Value = Value::Enum {
                variant_index: definition.variant_index(&variant_name.into()).unwrap(),
                payload: payload.into(),
            };
            ValuePrinter::print(&registry, shape, &value).unwrap()
        };
        assert_eq!(print("Dot", vec![]), "Shape::Dot");
        assert_eq!(print("Circle", vec![Value::Float(1.5)]), "(Shape::Circle 1.5f64)");
        assert_eq!(
            print("Rectangle", vec![Value::Float(1.0), Value::Float(2.0)]),
            "(Shape::Rectangle 1.0f64 2.0f64)"
        );
    }

    #[test]
    fn test_new_types_are_unboxed_at_runtime_but_printed_with_their_constructors() {
        let registry: TypeRegistry = TypeRegistry::new();
        let uuid: TypeId = registry
            .register_new_type(NewTypeDef::new("Uuid", TypeId::STRING))
            .unwrap();
        let user_id: TypeId = registry.register_new_type(NewTypeDef::new("UserId", uuid)).unwrap();
        assert_eq!(
            ValuePrinter::print(&registry, user_id, &string("x")).unwrap(),
            "(UserId (Uuid \"x\"))"
        );
    }

    /// An identifier that a small registry does not know, because it comes from another registry.
    fn unknown_type_id() -> TypeId {
        let other_registry: TypeRegistry = TypeRegistry::new();
        let mut unknown: TypeId = TypeId::UNIT;
        for index in 0..32 {
            unknown = other_registry
                .register_struct(StructDef::new(SmolStr::new(format!("Other{index}")), Vec::new()))
                .unwrap();
        }
        unknown
    }

    #[test]
    fn test_unknown_types_are_errors() {
        let registry: TypeRegistry = TypeRegistry::new();
        let unknown: TypeId = unknown_type_id();
        assert_eq!(
            ValuePrinter::print(&registry, unknown, &Value::Unit),
            Err(PrintError::UnknownType(unknown))
        );
    }

    fn ordered(value: Value) -> OrderedValue {
        OrderedValue::new(value)
    }

    #[test]
    fn test_lists_with_zero_one_and_many_elements() {
        let registry: TypeRegistry = TypeRegistry::new();
        let list: TypeId = registry.get_or_register_list(TypeId::I32);
        let print_list = |elements: Vec<i64>| {
            let value: Value = Value::List(elements.into_iter().map(Value::Int).collect());
            ValuePrinter::print(&registry, list, &value).unwrap()
        };
        assert_eq!(print_list(vec![]), "(empty (List Int32))");
        assert_eq!(print_list(vec![1]), "(list 1i32)");
        assert_eq!(print_list(vec![1, -2, 3]), "(list 1i32 -2i32 3i32)");
    }

    #[test]
    fn test_nested_lists_print_the_empty_list_with_its_type() {
        let registry: TypeRegistry = TypeRegistry::new();
        let inner: TypeId = registry.get_or_register_list(TypeId::STRING);
        let outer: TypeId = registry.get_or_register_list(inner);
        let value: Value = Value::List(
            vec![
                Value::List(Vector::new()),
                Value::List(vec![string("a")].into_iter().collect()),
            ]
            .into_iter()
            .collect(),
        );
        assert_eq!(
            ValuePrinter::print(&registry, outer, &value).unwrap(),
            "(list (empty (List String)) (list \"a\"))"
        );
    }

    #[test]
    fn test_sets_print_as_the_insertions_that_build_them() {
        let registry: TypeRegistry = TypeRegistry::new();
        let set: TypeId = registry.get_or_register_set(TypeId::CHAR);
        let print_set = |elements: Vec<char>| {
            let value: Value = Value::Set(
                elements
                    .into_iter()
                    .map(|element: char| ordered(Value::Char(element)))
                    .collect(),
            );
            ValuePrinter::print(&registry, set, &value).unwrap()
        };
        assert_eq!(print_set(vec![]), "(empty (Set Char))");
        assert_eq!(print_set(vec!['a']), "(insert (empty (Set Char)) 'a')");
        assert_eq!(
            print_set(vec!['b', 'a']),
            "(insert (insert (empty (Set Char)) 'a') 'b')"
        );
    }

    #[test]
    fn test_maps_print_as_the_insertions_that_build_them() {
        let registry: TypeRegistry = TypeRegistry::new();
        let map: TypeId = registry.get_or_register_map(TypeId::STRING, TypeId::F64);
        let print_map = |entries: Vec<(&str, f64)>| {
            let value: Value = Value::Map(
                entries
                    .into_iter()
                    .map(|(key, number): (&str, f64)| (ordered(string(key)), Value::Float(number)))
                    .collect(),
            );
            ValuePrinter::print(&registry, map, &value).unwrap()
        };
        assert_eq!(print_map(vec![]), "(empty (Map String Float64))");
        assert_eq!(
            print_map(vec![("a", 1.0)]),
            "(insert (empty (Map String Float64)) \"a\" 1.0f64)"
        );
        assert_eq!(
            print_map(vec![("b", 2.0), ("a", 1.0)]),
            "(insert (insert (empty (Map String Float64)) \"a\" 1.0f64) \"b\" 2.0f64)"
        );
    }

    #[test]
    fn test_options() {
        let registry: TypeRegistry = TypeRegistry::new();
        let option: TypeId = registry.get_or_register_option(TypeId::F64);
        assert_eq!(
            ValuePrinter::print(&registry, option, &Value::none()).unwrap(),
            "(Option::None Float64)"
        );
        assert_eq!(
            ValuePrinter::print(&registry, option, &Value::some(Value::Float(1.5))).unwrap(),
            "(Option::Some 1.5f64)"
        );
        let nested: TypeId = registry.get_or_register_option(option);
        assert_eq!(
            ValuePrinter::print(&registry, nested, &Value::some(Value::none())).unwrap(),
            "(Option::Some (Option::None Float64))"
        );
    }

    #[test]
    fn test_collection_elements_of_unknown_types_are_errors() {
        let registry: TypeRegistry = TypeRegistry::new();
        let unknown: TypeId = unknown_type_id();
        let list: TypeId = registry.get_or_register_list(unknown);
        let value: Value = Value::List(vec![Value::Int(1)].into_iter().collect());
        assert_eq!(
            ValuePrinter::print(&registry, list, &value),
            Err(PrintError::UnknownType(unknown))
        );
        assert_eq!(
            ValuePrinter::print(&registry, list, &Value::List(Vector::new())),
            Err(PrintError::UnknownType(list))
        );
        let option: TypeId = registry.get_or_register_option(unknown);
        assert_eq!(
            ValuePrinter::print(&registry, option, &Value::none()),
            Err(PrintError::UnknownType(unknown))
        );
    }

    #[test]
    #[should_panic(expected = "expected a list")]
    fn test_printing_a_value_that_is_not_a_list_as_a_list_panics() {
        let registry: TypeRegistry = TypeRegistry::new();
        let list: TypeId = registry.get_or_register_list(TypeId::I32);
        let _ = ValuePrinter::print(&registry, list, &Value::Unit);
    }

    #[test]
    #[should_panic(expected = "expected a set")]
    fn test_printing_a_value_that_is_not_a_set_as_a_set_panics() {
        let registry: TypeRegistry = TypeRegistry::new();
        let set: TypeId = registry.get_or_register_set(TypeId::I32);
        let _ = ValuePrinter::print(&registry, set, &Value::Unit);
    }

    #[test]
    #[should_panic(expected = "expected a map")]
    fn test_printing_a_value_that_is_not_a_map_as_a_map_panics() {
        let registry: TypeRegistry = TypeRegistry::new();
        let map: TypeId = registry.get_or_register_map(TypeId::I32, TypeId::I32);
        let _ = ValuePrinter::print(&registry, map, &Value::Unit);
    }
}

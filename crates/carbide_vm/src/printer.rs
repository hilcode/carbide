use crate::value::Value;
use carbide_types::{EnumDef, NewTypeDef, PrimitiveType, StructDef, TypeId, TypeKind, TypeRegistry, VariantDef};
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
    use crate::value::Value;
    use carbide_types::{EnumDef, FieldDef, NewTypeDef, StructDef, TypeId, TypeRegistry, VariantDef};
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

    #[test]
    fn test_unknown_types_are_errors() {
        let registry: TypeRegistry = TypeRegistry::new();
        let other_registry: TypeRegistry = TypeRegistry::new();
        let mut unknown: TypeId = TypeId::UNIT;
        for index in 0..8 {
            unknown = other_registry
                .register_new_type(NewTypeDef::new(SmolStr::new(format!("Other{index}")), TypeId::I32))
                .unwrap();
        }
        assert_eq!(
            ValuePrinter::print(&registry, unknown, &Value::Unit),
            Err(PrintError::UnknownType(unknown))
        );
    }
}

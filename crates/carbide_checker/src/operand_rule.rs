use crate::lookup::TypeLookup;
use carbide_ast::{Arity, Builtin};
use carbide_types::{PrimitiveType, TypeId, TypeKind};

/// What a built-in function requires of its operands, which all have one type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OperandRule {
    /// Numbers, producing a number of their type.
    Numeric,
    /// Numbers or characters, producing a `Bool`.
    Ordered,
    /// Values of a primitive type, producing a `Bool`.
    Primitive,
    /// `Bool`s, producing a `Bool`.
    Boolean,
    /// A float, producing a float of its type.
    Float,
}

impl OperandRule {
    const fn of(builtin: Builtin) -> Self {
        match builtin {
            Builtin::Add | Builtin::Subtract | Builtin::Multiply | Builtin::Divide | Builtin::Remainder => {
                Self::Numeric
            }
            Builtin::SquareRoot => Self::Float,
            Builtin::LessThan | Builtin::LessThanOrEqual | Builtin::GreaterThan | Builtin::GreaterThanOrEqual => {
                Self::Ordered
            }
            Builtin::Equal | Builtin::NotEqual => Self::Primitive,
            Builtin::And | Builtin::Or | Builtin::Xor | Builtin::Not => Self::Boolean,
        }
    }

    fn accepts(self, primitive_type: PrimitiveType) -> bool {
        match self {
            Self::Numeric => primitive_type.is_numeric(),
            Self::Ordered => primitive_type.is_numeric() || primitive_type == PrimitiveType::Char,
            Self::Primitive => true,
            Self::Boolean => primitive_type == PrimitiveType::Bool,
            Self::Float => primitive_type.is_float(),
        }
    }

    fn accepts_type(self, type_id: TypeId, lookup: TypeLookup<'_>) -> bool {
        matches!(&*lookup.kind_of(type_id), TypeKind::Primitive(primitive_type) if self.accepts(*primitive_type))
    }

    /// The operands that `builtin` requires.
    pub(crate) fn describe(builtin: Builtin) -> &'static str {
        match Self::of(builtin) {
            Self::Numeric => "two operands of the same numeric type",
            Self::Ordered => "two operands of the same numeric or `Char` type",
            Self::Primitive => "two operands of the same primitive type",
            Self::Boolean if builtin.arity() == Arity::ONE => "one `Bool` operand",
            Self::Boolean => "two `Bool` operands",
            Self::Float => "one `Float32` or `Float64` operand",
        }
    }

    const fn result_type(self, operand_type_id: TypeId) -> TypeId {
        match self {
            Self::Numeric | Self::Float => operand_type_id,
            Self::Ordered | Self::Primitive | Self::Boolean => TypeId::BOOL,
        }
    }

    /// The type that `builtin` produces for operands of the given types, of which there are as many as it takes.
    /// Gives `None` when the types are not acceptable.
    pub(crate) fn result_type_of(
        builtin: Builtin,
        operand_type_ids: &[TypeId],
        lookup: TypeLookup<'_>,
    ) -> Option<TypeId> {
        let rule: OperandRule = OperandRule::of(builtin);
        match operand_type_ids {
            [first, rest @ ..]
                if rest.iter().all(|type_id: &TypeId| type_id == first) && rule.accepts_type(*first, lookup) =>
            {
                Some(rule.result_type(*first))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::checker::Checker;
    use crate::module::Module;

    #[test]
    fn test_operands_that_are_accepted() {
        for (result, call) in [
            ("Int8", "(+ 1i8 2i8)"),
            ("Word128", "(- 1u128 2u128)"),
            ("Float32", "(* 1f32 2f32)"),
            ("Float64", "(/ 1f64 2f64)"),
            ("Int32", "(% 1i32 2i32)"),
            ("Float64", "(sqrt 2f64)"),
            ("Bool", "(< 1i32 2i32)"),
            ("Bool", "(<= 'a' 'b')"),
            ("Bool", "(> 1u8 2u8)"),
            ("Bool", "(>= 1f64 2f64)"),
            ("Bool", "(== \"a\" \"b\")"),
            ("Bool", "(!= () ())"),
            ("Bool", "(and true false)"),
            ("Bool", "(or true false)"),
            ("Bool", "(xor true false)"),
            ("Bool", "(not true)"),
        ] {
            let module: Module = Checker::accept(&format!("(function f () {result} {call})"));
            assert_eq!(module.functions().len(), 1);
        }
    }

    #[test]
    fn test_operands_that_are_rejected() {
        for (call, requirement, found) in [
            (
                "(+ 1i32 2i64)",
                "`+` needs two operands of the same numeric type",
                "`Int32`, `Int64`",
            ),
            (
                "(- true false)",
                "`-` needs two operands of the same numeric type",
                "`Bool`, `Bool`",
            ),
            (
                "(sqrt 2i32)",
                "`sqrt` needs one `Float32` or `Float64` operand",
                "`Int32`",
            ),
            (
                "(< \"a\" \"b\")",
                "`<` needs two operands of the same numeric or `Char` type",
                "`String`, `String`",
            ),
            (
                "(== (P) (P))",
                "`==` needs two operands of the same primitive type",
                "`P`, `P`",
            ),
            ("(and true 1i32)", "`and` needs two `Bool` operands", "`Bool`, `Int32`"),
            ("(not 1i32)", "`not` needs one `Bool` operand", "`Int32`"),
        ] {
            let source: String = format!("(struct P) (function f () Bool {call})");
            assert_eq!(
                Checker::reject(&source),
                format!("1:32: Built-in function {requirement}, found {found}")
            );
        }
    }

    #[test]
    fn test_operators_do_not_look_inside_new_types() {
        for (call, requirement) in [
            ("(+ a a)", "`+` needs two operands of the same numeric type"),
            ("(== a a)", "`==` needs two operands of the same primitive type"),
        ] {
            let source: String = format!("(new-type Health Float64)\n(function f ((a Health)) Bool {call})");
            assert_eq!(
                Checker::reject(&source),
                format!("2:31: Built-in function {requirement}, found `Health`, `Health`")
            );
        }
    }

    #[test]
    fn test_wrong_number_of_operands() {
        // The count is wrong before the unknown variable is looked at.
        for (call, message) in [
            ("(/)", "`/`: expected 2, found 0"),
            ("(* missing)", "`*`: expected 2, found 1"),
            ("(not true missing)", "`not`: expected 1, found 2"),
        ] {
            let source: String = format!("(function f () Bool {call})");
            assert_eq!(
                Checker::reject(&source),
                format!("1:21: Wrong number of arguments for {message}")
            );
        }
    }
}

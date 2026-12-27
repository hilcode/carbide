use crate::lookup::TypeLookup;
use carbide_types::{Arity, Builtin, OperandRule, PrimitiveType, TypeId};

/// How the checker types a call of a built-in function.
pub(crate) struct BuiltinSignature;

impl BuiltinSignature {
    /// The operands that `builtin` requires.
    pub(crate) fn describe_operands(builtin: Builtin) -> &'static str {
        match OperandRule::of(builtin) {
            OperandRule::Numeric => "two operands of the same numeric type",
            OperandRule::Ordered => "two operands of the same numeric or `Char` type",
            OperandRule::Primitive => "two operands of the same primitive type",
            OperandRule::Boolean if builtin.arity() == Arity::ONE => "one `Bool` operand",
            OperandRule::Boolean => "two `Bool` operands",
            OperandRule::Float => "one `Float32` or `Float64` operand",
        }
    }

    fn accepts_type(rule: OperandRule, type_id: TypeId, lookup: TypeLookup<'_>) -> bool {
        lookup
            .kind_of(type_id)
            .primitive_type()
            .is_some_and(|primitive_type: PrimitiveType| rule.accepts(primitive_type))
    }

    const fn result_type(rule: OperandRule, operand_type_id: TypeId) -> TypeId {
        match rule {
            OperandRule::Numeric | OperandRule::Float => operand_type_id,
            OperandRule::Ordered | OperandRule::Primitive | OperandRule::Boolean => TypeId::BOOL,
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
                if rest.iter().all(|type_id: &TypeId| type_id == first) && Self::accepts_type(rule, *first, lookup) =>
            {
                Some(Self::result_type(rule, *first))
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

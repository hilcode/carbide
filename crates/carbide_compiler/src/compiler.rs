use crate::error::CompileError;
use crate::function_compiler::{CompiledFunction, FunctionCompiler};
use crate::host_functions::HostFunctions;
use crate::stack_bounds::{FunctionDemand, StackBounds};
use carbide_ast::{FunctionDefinition, Module};
use carbide_vm::{FunctionEntry, OpCode, Program, Value};
use std::collections::HashMap;

/// Compiles a checked `Module` to a `Program`.
pub struct Compiler;

impl Compiler {
    /// Compiles every function of `module` to a program that runs the function `entry_name`, which takes no
    /// parameters.
    pub fn compile(module: &Module, entry_name: &str) -> Result<Program, CompileError> {
        let entry: &FunctionDefinition = module
            .find_function(entry_name)
            .ok_or_else(|| CompileError::EntryFunctionNotFound(entry_name.to_owned()))?;
        if !entry.parameters().is_empty() {
            return Err(CompileError::EntryFunctionHasParameters {
                name: entry.name().clone(),
                parameter_count: entry.parameters().len(),
            });
        }
        let function_indexes: HashMap<String, u32> = Self::index_functions(module);
        let mut constants: Vec<Value> = Vec::new();
        let mut host_functions: HostFunctions = HostFunctions::new(module);
        let compiled: Vec<CompiledFunction> = module
            .functions()
            .iter()
            .map(|function: &FunctionDefinition| {
                FunctionCompiler::compile(
                    function,
                    module.registry(),
                    &function_indexes,
                    &mut host_functions,
                    &mut constants,
                )
            })
            .collect();
        let program: Program = Self::assemble(compiled, constants, function_indexes[entry_name]);
        Ok(program.with_host_functions(host_functions.into_entries()))
    }

    /// Numbers the functions in source order. Every function has at least one node, so there are at most `u32::MAX`
    /// of them.
    fn index_functions(module: &Module) -> HashMap<String, u32> {
        let mut function_indexes: HashMap<String, u32> = HashMap::new();
        for (index, function) in module.functions().iter().enumerate() {
            let index: u32 = u32::try_from(index).expect("a module has at most `u32::MAX` functions");
            function_indexes.insert(function.name().as_str().to_owned(), index);
        }
        function_indexes
    }

    /// Lays the functions out one after the other.
    fn assemble(compiled: Vec<CompiledFunction>, constants: Vec<Value>, entry_index: u32) -> Program {
        let demands: Vec<FunctionDemand> = compiled
            .iter()
            .map(|function: &CompiledFunction| {
                FunctionDemand::new(
                    function.local_count() as usize,
                    function.peak_temporaries(),
                    function.call_sites().to_vec(),
                )
            })
            .collect();
        let bounds: StackBounds = StackBounds::compute(&demands, entry_index as usize);
        let mut instructions: Vec<OpCode> = Vec::new();
        let mut entries: Vec<FunctionEntry> = Vec::new();
        for function in &compiled {
            let first_instruction: u32 =
                u32::try_from(instructions.len()).expect("a program has at most `u32::MAX` instructions");
            entries.push(FunctionEntry::new(
                first_instruction,
                function.parameter_count(),
                function.local_count(),
            ));
            instructions.extend_from_slice(function.instructions());
        }
        Program::new(
            instructions,
            constants,
            entries,
            entry_index,
            bounds.max_stack_size(),
            bounds.max_call_depth(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Compiler;
    use crate::error::CompileError;
    use crate::test_support::{check, compile, compile_entry, run, run_main};
    use carbide_ast::{
        AstBuffer, AstBuilder, BinaryOperator, ChildCount, FunctionDefinition, FunctionReference, LiteralValue,
        MatchPattern, Module, NodeKind, NodeSpec, Operator, UnaryOperator,
    };
    use carbide_types::{StructDef, TypeId, TypeRegistry, VariantIndex};
    use carbide_vm::{OpCode, Program, Value, VmError};

    fn int(value: i64) -> Value {
        Value::Int(value)
    }

    fn float(value: f64) -> Value {
        Value::Float(value)
    }

    fn structure(fields: Vec<Value>) -> Value {
        Value::Struct(fields.into())
    }

    fn variant(variant_index: u16, payload: Vec<Value>) -> Value {
        Value::Enum {
            variant_index: VariantIndex::for_test(variant_index),
            payload: payload.into(),
        }
    }

    const SHAPES: &str = "(enum Shape (Circle Float64) (Rectangle Float64 Float64) (Dot)) \
                          (struct Point (x Float64) (y Float64)) (struct Line (start Point) (end Point)) \
                          (struct Empty) (new-type Meters Float64) (new-type Distance Meters)";

    fn run_with_types(return_type: &str, body: &str) -> Value {
        run(&format!("{SHAPES} (function main () {return_type} {body})")).unwrap()
    }

    // --- Entry function ---

    #[test]
    fn test_missing_entry_function() {
        assert_eq!(
            compile_entry("(function other () Int32 1i32)", "main").unwrap_err(),
            CompileError::EntryFunctionNotFound("main".to_owned())
        );
        assert_eq!(
            compile_entry("", "main").unwrap_err().to_string(),
            "The program has no function 'main' to run"
        );
    }

    #[test]
    fn test_entry_function_with_parameters() {
        let error: CompileError = compile_entry("(function main ((x Int32)) Int32 x)", "main").unwrap_err();
        assert_eq!(
            error,
            CompileError::EntryFunctionHasParameters {
                name: "main".into(),
                parameter_count: 1
            }
        );
        assert!(error.to_string().contains("takes 1 parameters"));
    }

    #[test]
    fn test_any_zero_parameter_function_can_be_the_entry() {
        let module: Module = check("(function one () Int32 1i32) (function two () Int32 2i32)");
        for (name, expected) in [("one", 1), ("two", 2)] {
            let program: Program = Compiler::compile(&module, name).unwrap();
            assert_eq!(carbide_vm::CarbideVm::new().execute(&program), Ok(int(expected)));
        }
    }

    // --- Literals ---

    #[test]
    fn test_literals_of_every_type() {
        let cases: Vec<(&str, &str, Value)> = vec![
            ("()", "()", Value::Unit),
            ("Bool", "true", Value::Bool(true)),
            ("Int8", "-8i8", int(-8)),
            ("Int16", "-16i16", int(-16)),
            ("Int32", "-32i32", int(-32)),
            ("Int64", "-64i64", int(-64)),
            ("Int128", "-128i128", Value::Int128(-128)),
            ("Word8", "8u8", Value::UInt(8)),
            ("Word16", "16u16", Value::UInt(16)),
            ("Word32", "32u32", Value::UInt(32)),
            ("Word64", "64u64", Value::UInt(64)),
            ("Word128", "128u128", Value::UInt128(128)),
            ("Float32", "1.5f32", float(1.5)),
            ("Float64", "2.5f64", float(2.5)),
            ("Char", "'x'", Value::Char('x')),
            ("String", "\"hello\"", Value::String("hello".into())),
        ];
        for (return_type, body, expected) in cases {
            assert_eq!(run_main(return_type, body), expected, "{body}");
        }
    }

    // --- Arithmetic ---

    #[test]
    fn test_integer_arithmetic() {
        assert_eq!(run_main("Int32", "(+ 2i32 3i32)"), int(5));
        assert_eq!(run_main("Int32", "(- 2i32 3i32)"), int(-1));
        assert_eq!(run_main("Int32", "(* 4i32 -3i32)"), int(-12));
        assert_eq!(run_main("Int32", "(/ -7i32 2i32)"), int(-3));
        assert_eq!(run_main("Int32", "(% -7i32 2i32)"), int(-1));
        assert_eq!(run_main("Word8", "(- 5u8 3u8)"), Value::UInt(2));
        assert_eq!(run_main("Int128", "(* 2i128 3i128)"), Value::Int128(6));
        assert_eq!(run_main("Word128", "(+ 2u128 3u128)"), Value::UInt128(5));
    }

    #[test]
    fn test_float_arithmetic() {
        assert_eq!(run_main("Float64", "(+ 1.5f64 2.0f64)"), float(3.5));
        assert_eq!(run_main("Float64", "(/ 1.0f64 4.0f64)"), float(0.25));
        assert_eq!(run_main("Float64", "(% 5.5f64 2.0f64)"), float(1.5));
        assert_eq!(run_main("Float64", "(/ 1.0f64 0.0f64)"), float(f64::INFINITY));
        assert_eq!(
            run_main("Float32", "(+ 0.1f32 0.2f32)"),
            float(f64::from(0.1f32 + 0.2f32))
        );
        assert_eq!(run_main("Float64", "(sqrt 16.0f64)"), float(4.0));
        assert_eq!(run_main("Float32", "(sqrt 2.0f32)"), float(f64::from(2.0f32.sqrt())));
    }

    #[test]
    fn test_nested_arithmetic_evaluates_in_order() {
        assert_eq!(
            run_main("Int32", "(- (* 6i32 7i32) (+ 1i32 (- 10i32 (* 2i32 3i32))))"),
            int(37)
        );
    }

    #[test]
    fn test_runtime_errors() {
        let cases: Vec<(&str, &str, VmError)> = vec![
            ("Int32", "(/ 1i32 0i32)", VmError::DivideByZero),
            ("Int32", "(% 1i32 0i32)", VmError::DivideByZero),
            ("Word64", "(/ 1u64 0u64)", VmError::DivideByZero),
            ("Float64", "(sqrt -1.0f64)", VmError::NegativeSquareRoot),
            ("Int8", "(+ 127i8 1i8)", VmError::IntegerOverflow),
            ("Int8", "(- -128i8 1i8)", VmError::IntegerOverflow),
            ("Int32", "(* 65536i32 65536i32)", VmError::IntegerOverflow),
            ("Int64", "(+ 9223372036854775807i64 1i64)", VmError::IntegerOverflow),
            ("Word8", "(- 0u8 1u8)", VmError::IntegerOverflow),
            ("Word16", "(+ 65535u16 1u16)", VmError::IntegerOverflow),
        ];
        for (return_type, body, expected) in cases {
            assert_eq!(
                run(&format!("(function main () {return_type} {body})")),
                Err(expected),
                "{body}"
            );
        }
    }

    #[test]
    fn test_runtime_error_in_a_called_function_stops_the_program() {
        let source: &str = "(function fail ((x Int32)) Int32 (/ x 0i32)) \
                            (function middle ((x Int32)) Int32 (+ 1i32 (fail x))) \
                            (function main () Int32 (+ 1i32 (middle 5i32)))";
        assert_eq!(run(source), Err(VmError::DivideByZero));
    }

    // --- Comparison and logic ---

    #[test]
    fn test_comparisons() {
        let cases: Vec<(&str, bool)> = vec![
            ("(< 1i32 2i32)", true),
            ("(< 2i32 2i32)", false),
            ("(<= 2i32 2i32)", true),
            ("(<= 3i32 2i32)", false),
            ("(> 3u8 2u8)", true),
            ("(> 2u8 2u8)", false),
            ("(>= 2.5f64 2.5f64)", true),
            ("(>= 2.0f64 2.5f64)", false),
            ("(< 'a' 'b')", true),
            ("(== 'a' 'b')", false),
            ("(== \"a\" \"a\")", true),
            ("(!= \"a\" \"b\")", true),
            ("(== () ())", true),
            ("(== 1i64 1i64)", true),
            ("(!= 1i64 1i64)", false),
            ("(== (sqrt 0.0f64) 0.0f64)", true),
        ];
        for (body, expected) in cases {
            assert_eq!(run_main("Bool", body), Value::Bool(expected), "{body}");
        }
    }

    #[test]
    fn test_boolean_logic() {
        let cases: Vec<(&str, bool)> = vec![
            ("(and true false)", false),
            ("(and true true)", true),
            ("(or false false)", false),
            ("(or false true)", true),
            ("(xor true true)", false),
            ("(xor true false)", true),
            ("(not true)", false),
            ("(not (and (or false true) (not false)))", false),
        ];
        for (body, expected) in cases {
            assert_eq!(run_main("Bool", body), Value::Bool(expected), "{body}");
        }
    }

    // --- Control flow ---

    #[test]
    fn test_if_takes_one_branch() {
        assert_eq!(run_main("Int32", "(if true 1i32 2i32)"), int(1));
        assert_eq!(run_main("Int32", "(if false 1i32 2i32)"), int(2));
    }

    #[test]
    fn test_if_does_not_evaluate_the_other_branch() {
        assert_eq!(run_main("Int32", "(if true 1i32 (/ 1i32 0i32))"), int(1));
        assert_eq!(run_main("Int32", "(if false (/ 1i32 0i32) 2i32)"), int(2));
    }

    #[test]
    fn test_nested_ifs_in_every_position() {
        let table: [(bool, bool, i64); 4] = [(true, true, 1), (true, false, 4), (false, true, 3), (false, false, 2)];
        for (a, b, expected) in table {
            let body: String = format!("(if (if {a} {b} (not {b})) (if {a} 1i32 2i32) (if {b} 3i32 4i32))");
            assert_eq!(run_main("Int32", &body), int(expected), "{a} {b}");
        }
    }

    #[test]
    fn test_if_as_an_operand_keeps_the_stack_balanced() {
        assert_eq!(
            run_main("Int32", "(+ 10i32 (+ (if true 1i32 2i32) (if false 3i32 4i32)))"),
            int(15)
        );
    }

    // --- Let ---

    #[test]
    fn test_let_with_one_and_many_bindings() {
        assert_eq!(run_main("Int32", "(let ((x 5i32)) (* x x))"), int(25));
        assert_eq!(
            run_main("Int32", "(let ((a 1i32) (b 2i32) (c 3i32)) (+ a (+ b c)))"),
            int(6)
        );
    }

    #[test]
    fn test_nested_lets_and_sibling_scopes_reuse_slots() {
        assert_eq!(
            run_main(
                "Int32",
                "(let ((a 1i32)) (let ((b (+ a 1i32))) (let ((c (+ b 1i32))) (+ a (+ b c)))))"
            ),
            int(6)
        );
        assert_eq!(
            run_main(
                "Int32",
                "(+ (let ((x 1i32)) x) (let ((y 2i32)) (+ y (let ((z 3i32)) z))))"
            ),
            int(6)
        );
        let program: Program = compile("(function main () Int32 (+ (let ((x 1i32)) x) (let ((y 2i32)) y)))");
        assert_eq!(program.entry_function().local_count(), 1);
    }

    #[test]
    fn test_let_bindings_do_not_see_each_other_but_the_body_sees_all() {
        assert_eq!(
            run(
                "(function f ((x Int32)) Int32 (let ((a (+ x 1i32)) (b (+ x 2i32))) (* a b))) \
                 (function main () Int32 (f 10i32))"
            )
            .unwrap(),
            int(132)
        );
    }

    // --- Calls ---

    #[test]
    fn test_calls_with_zero_one_and_many_arguments() {
        let source: &str = "(function zero () Int32 7i32) \
                            (function one ((x Int32)) Int32 (+ x 1i32)) \
                            (function many ((a Int32) (b Int32) (c Int32)) Int32 (- a (- b c))) \
                            (function main () Int32 (+ (zero) (+ (one 1i32) (many 10i32 4i32 1i32))))";
        assert_eq!(run(source), Ok(int(7 + 2 + 7)));
    }

    #[test]
    fn test_nested_calls_and_functions_defined_after_their_use() {
        let source: &str = "(function main () Int32 (square (square 3i32))) \
                            (function square ((x Int32)) Int32 (* x x))";
        assert_eq!(run(source), Ok(int(81)));
    }

    #[test]
    fn test_calls_keep_the_locals_and_temporaries_of_the_caller() {
        let source: &str = "(function double ((x Int32)) Int32 (let ((twice (* x 2i32))) twice)) \
                            (function main () Int32 (let ((a 1i32) (b 10i32)) (+ a (+ (double b) (+ b (double a))))))";
        assert_eq!(run(source), Ok(int(1 + 20 + 10 + 2)));
    }

    #[test]
    fn test_a_function_called_many_times_and_through_a_diamond() {
        let source: &str = "(function leaf ((x Int32)) Int32 (+ x 1i32)) \
                            (function left ((x Int32)) Int32 (leaf x)) \
                            (function right ((x Int32)) Int32 (leaf (leaf x))) \
                            (function main () Int32 (+ (left 0i32) (+ (right 0i32) (left (right 0i32)))))";
        assert_eq!(run(source), Ok(int(1 + 2 + 3)));
    }

    #[test]
    fn test_functions_taking_and_returning_structured_values() {
        let source: &str = "(struct Point (x Float64) (y Float64)) \
                            (function swap ((point Point)) Point (Point point.y point.x)) \
                            (function main () Point (swap (Point 1.0f64 2.0f64)))";
        assert_eq!(run(source), Ok(structure(vec![float(2.0), float(1.0)])));
    }

    // --- Structs, new-types, and enums ---

    #[test]
    fn test_structs_with_zero_one_and_many_fields() {
        assert_eq!(run_with_types("Empty", "Empty"), structure(vec![]));
        assert_eq!(run_with_types("Empty", "(Empty)"), structure(vec![]));
        assert_eq!(
            run_with_types("Point", "(Point 1.0f64 2.0f64)"),
            structure(vec![float(1.0), float(2.0)])
        );
        assert_eq!(
            run("(struct Single (value Int32)) (function main () Single (Single 4i32))"),
            Ok(structure(vec![int(4)]))
        );
    }

    #[test]
    fn test_field_access_at_each_depth() {
        let line: &str = "(Line (Point 1.0f64 2.0f64) (Point 3.0f64 4.0f64))";
        let body = |access: &str| format!("(let ((line {line})) {access})");
        assert_eq!(run_with_types("Float64", &body("line.start.x")), float(1.0));
        assert_eq!(run_with_types("Float64", &body("line.start.y")), float(2.0));
        assert_eq!(run_with_types("Float64", &body("line.end.x")), float(3.0));
        assert_eq!(
            run_with_types("Point", &body("line.end")),
            structure(vec![float(3.0), float(4.0)])
        );
    }

    #[test]
    fn test_new_types_are_stored_unboxed() {
        assert_eq!(run_with_types("Meters", "(Meters 2.5f64)"), float(2.5));
        assert_eq!(run_with_types("Distance", "(Distance (Meters 2.5f64))"), float(2.5));
    }

    #[test]
    fn test_unwrapping_new_types_by_matching() {
        assert_eq!(
            run_with_types("Float64", "(match (Meters 2.5f64) ((Meters value) (* value 2.0f64)))"),
            float(5.0)
        );
        assert_eq!(
            run_with_types(
                "Float64",
                "(match (Distance (Meters 1.5f64)) ((Distance (Meters value)) (+ value 1.0f64)))"
            ),
            float(2.5)
        );
        assert_eq!(
            run_with_types("Meters", "(match (Distance (Meters 1.5f64)) ((Distance inner) inner))"),
            float(1.5)
        );
    }

    #[test]
    fn test_enum_variants_with_zero_one_and_many_payload_values() {
        assert_eq!(run_with_types("Shape", "Shape::Dot"), variant(2, vec![]));
        assert_eq!(run_with_types("Shape", "(Shape::Dot)"), variant(2, vec![]));
        assert_eq!(
            run_with_types("Shape", "(Shape::Circle 1.0f64)"),
            variant(0, vec![float(1.0)])
        );
        assert_eq!(
            run_with_types("Shape", "(Shape::Rectangle 1.0f64 2.0f64)"),
            variant(1, vec![float(1.0), float(2.0)])
        );
    }

    // --- Match ---

    fn area(shape: &str) -> Value {
        run_with_types(
            "Float64",
            &format!(
                "(match {shape} ((Shape::Circle radius) (* radius radius)) \
                 ((Shape::Rectangle width height) (* width height)) (Shape::Dot 0.0f64))"
            ),
        )
    }

    #[test]
    fn test_match_selects_each_variant() {
        assert_eq!(area("(Shape::Circle 3.0f64)"), float(9.0));
        assert_eq!(area("(Shape::Rectangle 3.0f64 4.0f64)"), float(12.0));
        assert_eq!(area("Shape::Dot"), float(0.0));
    }

    #[test]
    fn test_match_with_one_arm() {
        assert_eq!(run_main("Int32", "(match 5i32 (value (+ value 1i32)))"), int(6));
        assert_eq!(run_with_types("Float64", "(match Empty (Empty 1.0f64))"), float(1.0));
    }

    #[test]
    fn test_match_arms_are_tried_in_order() {
        let body = |shape: &str| format!("(match {shape} ((Shape::Circle radius) 1i32) (other 2i32))");
        assert_eq!(run_with_types("Int32", &body("(Shape::Circle 1.0f64)")), int(1));
        assert_eq!(run_with_types("Int32", &body("Shape::Dot")), int(2));
        assert_eq!(
            run_with_types(
                "Int32",
                "(match (Shape::Circle 1.0f64) (other 2i32) ((Shape::Circle radius) 1i32))"
            ),
            int(2)
        );
    }

    #[test]
    fn test_match_on_a_struct_binds_its_fields() {
        assert_eq!(
            run_with_types("Float64", "(match (Point 3.0f64 4.0f64) ((Point x y) (+ x y)))"),
            float(7.0)
        );
        assert_eq!(
            run_with_types(
                "Float64",
                "(match (Line (Point 1.0f64 2.0f64) (Point 3.0f64 4.0f64)) ((Line (Point x1 y1) (Point x2 y2)) (+ (+ x1 y1) (+ x2 y2))))"
            ),
            float(10.0)
        );
    }

    #[test]
    fn test_match_with_nested_enum_patterns() {
        let source: &str = "(enum Maybe (Just Int32) (Nothing)) (enum Pair (Both Maybe Maybe) (Neither)) \
                            (function describe ((pair Pair)) Int32 \
                              (match pair \
                                ((Pair::Both (Maybe::Just left) (Maybe::Just right)) (+ left right)) \
                                ((Pair::Both (Maybe::Just left) Maybe::Nothing) left) \
                                ((Pair::Both Maybe::Nothing (Maybe::Just right)) (- 0i32 right)) \
                                ((Pair::Both Maybe::Nothing Maybe::Nothing) 0i32) \
                                (Pair::Neither 99i32))) \
                            (function main () Int32 \
                              (+ (describe (Pair::Both (Maybe::Just 1i32) (Maybe::Just 2i32))) \
                              (+ (describe (Pair::Both (Maybe::Just 10i32) Maybe::Nothing)) \
                              (+ (describe (Pair::Both Maybe::Nothing (Maybe::Just 100i32))) \
                              (+ (describe (Pair::Both Maybe::Nothing Maybe::Nothing)) \
                                 (describe Pair::Neither))))))";
        assert_eq!(run(source), Ok(int(3 + 10 - 100 + 99)));
    }

    #[test]
    fn test_match_as_an_operand_and_inside_other_matches() {
        assert_eq!(
            run_with_types(
                "Float64",
                "(+ 1.0f64 (match (Shape::Circle 2.0f64) ((Shape::Circle r) (match (Shape::Dot) \
                 ((Shape::Circle inner) inner) (Shape::Dot r) ((Shape::Rectangle w h) w))) \
                 ((Shape::Rectangle w h) w) (Shape::Dot 0.0f64)))"
            ),
            float(3.0)
        );
    }

    #[test]
    fn test_match_in_a_called_function_with_a_parameter_scrutinee() {
        let source: &str = "(enum Light (Red) (Green)) \
                            (function go ((light Light)) Bool (match light (Light::Red false) (Light::Green true))) \
                            (function main () Bool (and (go Light::Green) (not (go Light::Red))))";
        assert_eq!(run(source), Ok(Value::Bool(true)));
    }

    #[test]
    fn test_failure_branch_of_a_refutable_last_arm_is_unreachable() {
        let refutable: Program = compile(
            "(enum Light (Red) (Green)) (function main () Int32 (match Light::Red (Light::Red 1i32) (Light::Green 2i32)))",
        );
        assert_eq!(
            refutable
                .instructions()
                .iter()
                .filter(|instruction: &&OpCode| **instruction == OpCode::Unreachable)
                .count(),
            1
        );
        let irrefutable: Program = compile("(function main () Int32 (match 1i32 (value value)))");
        assert!(!irrefutable.instructions().contains(&OpCode::Unreachable));
    }

    // --- Static stack bounds ---

    #[test]
    fn test_stack_bounds_of_simple_programs() {
        let cases: Vec<(&str, usize, usize)> = vec![
            ("(function main () Int32 1i32)", 1, 1),
            ("(function main () Int32 (+ 1i32 2i32))", 2, 1),
            ("(function main () Int32 (+ 1i32 (+ 2i32 3i32)))", 3, 1),
            ("(function main () Int32 (let ((x 1i32)) (+ x x)))", 3, 1),
            ("(function f () Int32 1i32) (function main () Int32 (f))", 1, 2),
            (
                "(function f ((x Int32)) Int32 x) (function main () Int32 (+ 1i32 (f 2i32)))",
                3,
                2,
            ),
        ];
        for (source, max_stack_size, max_call_depth) in cases {
            let program: Program = compile(source);
            assert_eq!(program.max_stack_size(), max_stack_size, "{source}");
            assert_eq!(program.max_call_depth(), max_call_depth, "{source}");
        }
    }

    #[test]
    fn test_stack_bounds_ignore_functions_that_the_entry_does_not_call() {
        let program: Program =
            compile("(function deep ((x Int32)) Int32 (+ x (+ x (+ x x)))) (function main () Int32 1i32)");
        assert_eq!(program.max_stack_size(), 1);
        assert_eq!(program.max_call_depth(), 1);
    }

    #[test]
    fn test_stack_bounds_of_a_long_chain_of_calls() {
        let mut source: String = String::from("(function f0 ((x Int32)) Int32 x)");
        for index in 1..=50 {
            source.push_str(&format!(
                "(function f{index} ((x Int32)) Int32 (f{} (+ x 1i32)))",
                index - 1
            ));
        }
        source.push_str("(function main () Int32 (f50 0i32))");
        let program: Program = compile(&source);
        assert_eq!(program.max_call_depth(), 52);
        assert_eq!(run(&source), Ok(int(50)));
    }

    #[test]
    fn test_calls_that_double_at_every_level_run_within_the_stack_bounds() {
        let mut source: String = String::from("(function f0 () Int32 1i32)");
        for index in 1..=10 {
            source.push_str(&format!("(function f{index} () Int32 (+ (f{0}) (f{0})))", index - 1));
        }
        source.push_str("(function main () Int32 (f10))");
        assert_eq!(run(&source), Ok(int(1024)));
    }

    #[test]
    fn test_stack_bounds_hold_for_a_busy_program() {
        let source: &str = "(enum Shape (Circle Float64) (Rectangle Float64 Float64) (Dot)) \
                            (struct Point (x Float64) (y Float64)) \
                            (function norm ((point Point)) Float64 (sqrt (+ (* point.x point.x) (* point.y point.y)))) \
                            (function area ((shape Shape)) Float64 \
                              (match shape \
                                ((Shape::Circle radius) (norm (Point radius radius))) \
                                ((Shape::Rectangle width height) (let ((diagonal (norm (Point width height)))) \
                                    (+ diagonal (+ width height)))) \
                                (Shape::Dot 0.0f64))) \
                            (function main () Float64 \
                              (+ (area (Shape::Rectangle 3.0f64 4.0f64)) (+ (area Shape::Dot) (area (Shape::Circle 0.0f64)))))";
        assert_eq!(run(source), Ok(float(12.0)));
    }

    // --- Invariants of checked modules ---

    fn single_node_module(node: NodeSpec, return_type_id: TypeId) -> Module {
        let mut builder: AstBuilder = AstBuilder::new();
        builder.push(node);
        hand_built_module(TypeRegistry::new(), builder, return_type_id)
    }

    /// A module whose `main` has the nodes of `builder` as its body.
    fn hand_built_module(registry: TypeRegistry, builder: AstBuilder, return_type_id: TypeId) -> Module {
        let body: AstBuffer = builder.finish().unwrap();
        let main: FunctionDefinition = FunctionDefinition::new("main", Vec::new(), return_type_id, body);
        Module::new(registry, Vec::new(), vec![main])
    }

    #[test]
    #[should_panic(expected = "the checker resolves variable 'x'")]
    fn test_unresolved_variable_panics() {
        let _ = Compiler::compile(
            &single_node_module(NodeSpec::variable("x", TypeId::I32), TypeId::I32),
            "main",
        );
    }

    #[test]
    #[should_panic(expected = "the checker resolves function 'missing'")]
    fn test_unresolved_function_panics() {
        let call: NodeSpec = NodeSpec::function_call("missing", TypeId::I32, ChildCount::NONE);
        let _ = Compiler::compile(&single_node_module(call, TypeId::I32), "main");
    }

    #[test]
    #[should_panic(expected = "only accepts primitive arguments for `+`")]
    fn test_builtin_on_a_type_that_is_not_primitive_panics() {
        let registry: TypeRegistry = TypeRegistry::new();
        let point: TypeId = registry.register_struct(StructDef::new("Point", Vec::new())).unwrap();
        let operand = || NodeSpec::construct_struct(point, ChildCount::NONE);
        let mut builder: AstBuilder = AstBuilder::new();
        builder.push(operand()).push(operand()).push(NodeSpec::operator_call(
            Operator::Binary(BinaryOperator::Add),
            TypeId::I32,
        ));
        let _ = Compiler::compile(&hand_built_module(registry, builder, TypeId::I32), "main");
    }

    #[test]
    #[should_panic(expected = "the checker only maps over lists")]
    fn test_map_of_something_that_is_not_a_list_panics() {
        let mut builder: AstBuilder = AstBuilder::new();
        let function: FunctionReference<UnaryOperator> = FunctionReference::Operator(UnaryOperator::SquareRoot);
        builder
            .push(NodeSpec::literal(LiteralValue::I32(1)))
            .push(NodeSpec::map(function, TypeId::I32));
        let _ = Compiler::compile(&hand_built_module(TypeRegistry::new(), builder, TypeId::I32), "main");
    }

    // --- Size of the output ---

    fn pattern_size(pattern: &MatchPattern) -> usize {
        match pattern {
            MatchPattern::Binding { .. } => 1,
            MatchPattern::Constructor { fields, .. } => 1 + fields.iter().map(pattern_size).sum::<usize>(),
        }
    }

    /// The nodes of a module plus the nodes of its patterns, and its number of functions.
    fn source_size(module: &Module) -> (usize, usize) {
        let mut size: usize = 0;
        for function in module.functions() {
            size += function.body().node_refs().len();
            for node in function.body().node_refs() {
                if let NodeKind::Match { patterns } = node.kind() {
                    size += patterns.iter().map(pattern_size).sum::<usize>();
                }
            }
        }
        (size, module.functions().len())
    }

    #[test]
    fn test_compilation_emits_at_most_four_instructions_per_node() {
        let sums: String = (0..200).fold("1i32".to_owned(), |sum, _| format!("(+ {sum} 1i32)"));
        let ifs: String = (0..200).fold("1i32".to_owned(), |inner, _| format!("(if true {inner} 2i32)"));
        let lets: String = (0..100).fold("1i32".to_owned(), |inner, index| {
            format!("(let ((x{index} 1i32)) (+ x{index} {inner}))")
        });
        let matches: &str = "(match (Shape::Rectangle 1.0f64 2.0f64) ((Shape::Circle radius) 1i32) \
                             ((Shape::Rectangle width height) 2i32) (Shape::Dot 3i32))";
        let matches_of_structs: &str =
            "(match (Line (Point 1.0f64 2.0f64) (Point 3.0f64 4.0f64)) ((Line (Point a b) (Point c d)) 1i32))";
        let sources: Vec<String> = vec![
            format!("{SHAPES} (function main () Int32 {sums})"),
            format!("{SHAPES} (function main () Int32 {ifs})"),
            format!("{SHAPES} (function main () Int32 {lets})"),
            format!("{SHAPES} (function main () Int32 {matches})"),
            format!("{SHAPES} (function main () Int32 {matches_of_structs})"),
            format!("{SHAPES} (function f ((x Int32)) Int32 x) (function main () Int32 (f (f 1i32)))"),
        ];
        for source in sources {
            let (size, function_count): (usize, usize) = source_size(&check(&source));
            let instruction_count: usize = compile(&source).instructions().len();
            assert!(
                instruction_count <= 4 * size + function_count,
                "{instruction_count} instructions for size {size}"
            );
        }
    }

    mod collections {
        use crate::test_support::{compile, run, run_main};
        use carbide_vm::{OpCode, OrderedValue, Program, Value, VmError};

        fn int(value: i64) -> Value {
            Value::Int(value)
        }

        fn float(value: f64) -> Value {
            Value::Float(value)
        }

        fn list(values: Vec<Value>) -> Value {
            Value::List(values.into_iter().collect())
        }

        fn ints(values: &[i64]) -> Value {
            list(values.iter().copied().map(int).collect())
        }

        fn set(values: &[i64]) -> Value {
            Value::Set(
                values
                    .iter()
                    .map(|&value: &i64| OrderedValue::new(int(value)))
                    .collect(),
            )
        }

        fn map(entries: &[(i64, i64)]) -> Value {
            Value::Map(
                entries
                    .iter()
                    .map(|&(key, value): &(i64, i64)| (OrderedValue::new(int(key)), int(value)))
                    .collect(),
            )
        }

        const INTS: &str = "(List Int64)";

        fn run_ints(return_type: &str, body: &str) -> Value {
            run_main(return_type, body)
        }

        #[test]
        fn test_empty_collections_and_list_literals() {
            assert_eq!(run_ints(INTS, "(empty (List Int64))"), ints(&[]));
            assert_eq!(run_ints("(Map Int64 Int64)", "(empty (Map Int64 Int64))"), map(&[]));
            assert_eq!(run_ints("(Set Int64)", "(empty (Set Int64))"), set(&[]));
            assert_eq!(run_ints(INTS, "(list 7i64)"), ints(&[7]));
            assert_eq!(run_ints(INTS, "(list 1i64 2i64 3i64)"), ints(&[1, 2, 3]));
            assert_eq!(
                run_ints("(List (List Int64))", "(list (empty (List Int64)) (list 1i64))"),
                list(vec![ints(&[]), ints(&[1])])
            );
        }

        #[test]
        fn test_size_get_first_and_last_of_empty_single_and_many_lists() {
            for (elements, size) in [
                ("(empty (List Int64))", 0),
                ("(list 4i64)", 1),
                ("(list 4i64 5i64 6i64)", 3),
            ] {
                assert_eq!(run_ints("Word64", &format!("(size {elements})")), Value::UInt(size));
            }
            assert_eq!(
                run_ints("(Option Int64)", "(first (empty (List Int64)))"),
                Value::none()
            );
            assert_eq!(run_ints("(Option Int64)", "(last (list 4i64))"), Value::some(int(4)));
            assert_eq!(
                run_ints("(Option Int64)", "(first (list 4i64 5i64))"),
                Value::some(int(4))
            );
            assert_eq!(
                run_ints("(Option Int64)", "(last (list 4i64 5i64))"),
                Value::some(int(5))
            );
            assert_eq!(
                run_ints("(Option Int64)", "(get (list 4i64 5i64) 1u64)"),
                Value::some(int(5))
            );
            assert_eq!(run_ints("(Option Int64)", "(get (list 4i64 5i64) 2u64)"), Value::none());
        }

        #[test]
        fn test_append_prepend_and_concat() {
            assert_eq!(run_ints(INTS, "(append (empty (List Int64)) 1i64)"), ints(&[1]));
            assert_eq!(run_ints(INTS, "(append (list 1i64 2i64) 3i64)"), ints(&[1, 2, 3]));
            assert_eq!(run_ints(INTS, "(prepend (list 1i64 2i64) 0i64)"), ints(&[0, 1, 2]));
            assert_eq!(
                run_ints(INTS, "(concat (list 1i64) (list 2i64 3i64))"),
                ints(&[1, 2, 3])
            );
            assert_eq!(
                run_ints(INTS, "(concat (empty (List Int64)) (empty (List Int64)))"),
                ints(&[])
            );
        }

        #[test]
        fn test_collections_are_persistent() {
            let source: &str = "(function main () (List Int64) \
                (let ((original (list 1i64 2i64))) \
                  (let ((extended (append original 3i64))) \
                    (concat original extended))))";
            assert_eq!(run(source).unwrap(), ints(&[1, 2, 1, 2, 3]));
        }

        #[test]
        fn test_maps_with_zero_one_and_many_entries() {
            let build: &str = "(insert (insert (empty (Map Int64 Int64)) 2i64 20i64) 1i64 10i64)";
            assert_eq!(run_ints("(Map Int64 Int64)", build), map(&[(1, 10), (2, 20)]));
            assert_eq!(
                run_ints("(Map Int64 Int64)", "(insert (empty (Map Int64 Int64)) 1i64 10i64)"),
                map(&[(1, 10)])
            );
            assert_eq!(
                run_ints("(Map Int64 Int64)", &format!("(insert {build} 1i64 99i64)")),
                map(&[(1, 99), (2, 20)])
            );
            assert_eq!(
                run_ints("(Option Int64)", &format!("(get {build} 2i64)")),
                Value::some(int(20))
            );
            assert_eq!(
                run_ints("(Option Int64)", &format!("(get {build} 3i64)")),
                Value::none()
            );
            assert_eq!(run_ints("Bool", &format!("(contains {build} 1i64)")), Value::Bool(true));
            assert_eq!(
                run_ints("Bool", &format!("(contains {build} 3i64)")),
                Value::Bool(false)
            );
            assert_eq!(
                run_ints("(Map Int64 Int64)", &format!("(remove {build} 1i64)")),
                map(&[(2, 20)])
            );
            assert_eq!(
                run_ints("(Map Int64 Int64)", &format!("(remove {build} 5i64)")),
                map(&[(1, 10), (2, 20)])
            );
            assert_eq!(run_ints("Word64", &format!("(size {build})")), Value::UInt(2));
            assert_eq!(run_ints("Word64", "(size (empty (Map Int64 Int64)))"), Value::UInt(0));
        }

        #[test]
        fn test_sets_with_zero_one_and_many_elements() {
            let build: &str = "(insert (insert (insert (empty (Set Int64)) 3i64) 1i64) 3i64)";
            assert_eq!(run_ints("(Set Int64)", build), set(&[1, 3]));
            assert_eq!(run_ints("Word64", &format!("(size {build})")), Value::UInt(2));
            assert_eq!(run_ints("Bool", &format!("(contains {build} 3i64)")), Value::Bool(true));
            assert_eq!(
                run_ints("Bool", &format!("(contains {build} 2i64)")),
                Value::Bool(false)
            );
            assert_eq!(run_ints("(Set Int64)", &format!("(remove {build} 3i64)")), set(&[1]));
            assert_eq!(run_ints("(Set Int64)", "(remove (empty (Set Int64)) 3i64)"), set(&[]));
        }

        #[test]
        fn test_keys_may_be_floats_strings_and_structs() {
            assert_eq!(
                run_main("Bool", "(contains (insert (empty (Set Float64)) 0.5f64) 0.5f64)"),
                Value::Bool(true)
            );
            assert_eq!(
                run_main(
                    "Word64",
                    "(size (insert (insert (empty (Set Float64)) 0.0f64) -0.0f64))"
                ),
                Value::UInt(1)
            );
            assert_eq!(
                run_main(
                    "(Option Int32)",
                    "(get (insert (empty (Map String Int32)) \"a\" 1i32) \"a\")"
                ),
                Value::some(Value::Int(1))
            );
            let program: String = "(struct Point (x Int32) (y Int32)) \
                (function main () Bool (contains (insert (empty (Set Point)) (Point 1i32 2i32)) (Point 1i32 2i32)))"
                .to_owned();
            assert_eq!(run(&program).unwrap(), Value::Bool(true));
        }

        #[test]
        fn test_options_are_built_and_matched() {
            assert_eq!(run_main("(Option Int32)", "(Option::None Int32)"), Value::none());
            assert_eq!(
                run_main("(Option Int32)", "(Option::Some 4i32)"),
                Value::some(Value::Int(4))
            );
            assert_eq!(
                run_main("(Option (Option Int32))", "(Option::Some (Option::None Int32))"),
                Value::some(Value::none())
            );
            let unwrap_or: &str = "(function unwrap-or ((maybe (Option Int32)) (fallback Int32)) Int32 \
                (match maybe ((Option::Some value) value) (Option::None fallback)))";
            for (argument, expected) in [("(Option::None Int32)", 9), ("(Option::Some 4i32)", 4)] {
                let source: String = format!("{unwrap_or} (function main () Int32 (unwrap-or {argument} 9i32))");
                assert_eq!(run(&source).unwrap(), Value::Int(expected));
            }
        }

        #[test]
        fn test_map_of_zero_one_and_many_elements() {
            let square: &str = "(function square ((x Int64)) Int64 (* x x))";
            for (input, expected) in [
                ("(empty (List Int64))", ints(&[])),
                ("(list 3i64)", ints(&[9])),
                ("(list 1i64 2i64 3i64)", ints(&[1, 4, 9])),
            ] {
                let source: String = format!("{square} (function main () {INTS} (map square {input}))");
                assert_eq!(run(&source).unwrap(), expected);
            }
        }

        #[test]
        fn test_map_may_change_the_type_of_the_elements() {
            let source: &str = "(function is-positive ((x Int64)) Bool (> x 0i64)) \
                (function main () (List Bool) (map is-positive (list -1i64 0i64 1i64)))";
            assert_eq!(
                run(source).unwrap(),
                list(vec![Value::Bool(false), Value::Bool(false), Value::Bool(true)])
            );
        }

        #[test]
        fn test_map_and_fold_with_operators() {
            assert_eq!(
                run_main("(List Float64)", "(map sqrt (list 4.0f64 9.0f64))"),
                list(vec![float(2.0), float(3.0)])
            );
            assert_eq!(
                run_main("(List Bool)", "(map not (list true false))"),
                list(vec![Value::Bool(false), Value::Bool(true)])
            );
            assert_eq!(
                run_main("(List Float64)", "(map sqrt (empty (List Float64)))"),
                list(vec![])
            );
            assert_eq!(run_main("Int64", "(fold + 0i64 (list 1i64 2i64 3i64))"), int(6));
            assert_eq!(run_main("Int64", "(fold + 5i64 (empty (List Int64)))"), int(5));
            assert_eq!(run_main("Int64", "(fold - 10i64 (list 1i64))"), int(9));
            assert_eq!(run_main("Int64", "(fold - 10i64 (list 1i64 2i64))"), int(7));
            assert_eq!(
                run_main("Bool", "(fold and true (list true false true))"),
                Value::Bool(false)
            );
            assert_eq!(
                run_main("Int64", "(fold + 0i64 (insert (insert (empty (Set Int64)) 4i64) 5i64))"),
                int(9)
            );
        }

        #[test]
        fn test_fold_with_functions_over_lists_sets_and_maps() {
            let functions: &str =
                "(function add-entry ((total Int64) (key Int64) (value Int64)) Int64 (+ total (* key value))) \
                (function add-element ((total Int64) (element Int64)) Int64 (+ (* total 10i64) element))";
            let run_with = |body: &str| run(&format!("{functions} (function main () Int64 {body})")).unwrap();
            assert_eq!(run_with("(fold add-element 0i64 (list 1i64 2i64 3i64))"), int(123));
            assert_eq!(run_with("(fold add-element 7i64 (empty (List Int64)))"), int(7));
            assert_eq!(
                run_with("(fold add-element 0i64 (insert (insert (empty (Set Int64)) 2i64) 1i64))"),
                int(12)
            );
            let entries: &str = "(insert (insert (empty (Map Int64 Int64)) 2i64 5i64) 3i64 7i64)";
            assert_eq!(run_with(&format!("(fold add-entry 0i64 {entries})")), int(31));
            assert_eq!(run_with("(fold add-entry 4i64 (empty (Map Int64 Int64)))"), int(4));
        }

        #[test]
        fn test_functions_called_by_map_and_fold_may_call_other_functions() {
            let source: &str = "(function double ((x Int64)) Int64 (* x 2i64)) \
                (function quadruple ((x Int64)) Int64 (double (double x))) \
                (function add-quadruple ((total Int64) (x Int64)) Int64 (+ total (quadruple x))) \
                (function main () Int64 (fold add-quadruple 0i64 (map quadruple (list 1i64 2i64))))";
            assert_eq!(run(source).unwrap(), int(4 * (4 + 8)));
        }

        #[test]
        fn test_map_and_fold_inside_functions_called_repeatedly_and_nested() {
            let source: &str = "(function sum ((values (List Int64))) Int64 (fold + 0i64 values)) \
                (function double ((x Int64)) Int64 (* x 2i64)) \
                (function sum-of-doubles ((values (List Int64))) Int64 (sum (map double values))) \
                (function main () Int64 \
                  (fold + 0i64 (map sum-of-doubles (list (list 1i64 2i64) (empty (List Int64)) (list 3i64)))))";
            assert_eq!(run(source).unwrap(), int(12));
        }

        #[test]
        fn test_fold_accumulates_structured_values() {
            let source: &str = "(struct Totals (count Int64) (sum Int64)) \
                (function tally ((totals Totals) (x Int64)) Totals (Totals (+ totals.count 1i64) (+ totals.sum x))) \
                (function main () Totals (fold tally (Totals 0i64 0i64) (list 5i64 6i64)))";
            assert_eq!(run(source).unwrap(), Value::Struct(vec![int(2), int(11)].into()));
        }

        #[test]
        fn test_the_sum_of_squares_of_the_design() {
            let source: &str = "(function square ((x Float64)) Float64 (* x x)) \
                (function sum-of-squares ((values (List Float64))) Float64 (fold + 0.0f64 (map square values))) \
                (function main () Float64 (sum-of-squares (list 1.0f64 2.0f64 3.0f64)))";
            assert_eq!(run(source).unwrap(), float(14.0));
        }

        #[test]
        fn test_errors_in_called_functions_stop_the_program() {
            let divide: &str = "(function invert ((x Int64)) Int64 (/ 1i64 x))";
            assert_eq!(
                run(&format!(
                    "{divide} (function main () (List Int64) (map invert (list 1i64 0i64)))"
                )),
                Err(VmError::DivideByZero)
            );
            assert_eq!(
                run("(function main () Int64 (fold / 1i64 (list 0i64)))"),
                Err(VmError::DivideByZero)
            );
            assert_eq!(
                run("(function main () (List Float64) (map sqrt (list -1.0f64)))"),
                Err(VmError::NegativeSquareRoot)
            );
            assert_eq!(
                run(&format!(
                    "{divide} (function main () Int64 (fold + 0i64 (map invert (list 1i64 0i64))))"
                )),
                Err(VmError::DivideByZero)
            );
        }

        #[test]
        fn test_a_loop_function_counts_toward_the_call_depth() {
            let program: Program = compile(
                "(function square ((x Int64)) Int64 (* x x)) \
                 (function main () (List Int64) (map square (list 1i64)))",
            );
            assert_eq!(program.max_call_depth(), 2);
            assert!(program.instructions().contains(&OpCode::MapFunction(0)));
        }

        #[test]
        fn test_compilation_of_collections_emits_one_instruction_per_node() {
            let program: Program = compile("(function main () Word64 (size (list 1i64 2i64)))");
            // Two constants, `MakeList`, `CallCollection`, and `Return`.
            assert_eq!(program.instructions().len(), 5);
        }
    }

    mod host_functions {
        use crate::test_support::{compile, run_with_hosts};
        use carbide_vm::{
            CarbideVm, HostError, HostFunctionEntry, HostRegistry, HostSignature, HostType, OpCode, Program, Value,
            VmError,
        };
        use smol_str::SmolStr;

        /// The numbers among `arguments`; anything else is a failure of the host function.
        fn numbers(arguments: &[Value]) -> Result<Vec<f64>, HostError> {
            arguments
                .iter()
                .map(|argument: &Value| match argument {
                    Value::Float(value) => Ok(*value),
                    Value::Int(value) => Ok(*value as f64),
                    _ => Err(HostError::new("expected numbers")),
                })
                .collect()
        }

        #[test]
        fn test_numbers() {
            assert_eq!(numbers(&[]), Ok(Vec::new()));
            assert_eq!(numbers(&[Value::Float(1.5), Value::Int(2)]), Ok(vec![1.5, 2.0]));
            assert_eq!(numbers(&[Value::Bool(true)]), Err(HostError::new("expected numbers")));
        }

        fn signature(parameter_types: &[HostType], return_type: HostType) -> HostSignature {
            HostSignature::new(parameter_types.to_vec(), return_type)
        }

        fn registry() -> HostRegistry<f64> {
            let mut registry: HostRegistry<f64> = HostRegistry::new();
            registry
                .register(
                    "gravity",
                    signature(&[], HostType::Float64),
                    |context: &f64, _: &[Value]| Ok(Value::Float(*context)),
                )
                .unwrap();
            registry
                .register(
                    "halve",
                    signature(&[HostType::Float64], HostType::Float64),
                    |_: &f64, arguments: &[Value]| Ok(Value::Float(numbers(arguments).unwrap()[0] / 2.0)),
                )
                .unwrap();
            registry
                .register(
                    "blend",
                    signature(
                        &[HostType::Float64, HostType::Float64, HostType::Int64],
                        HostType::Float64,
                    ),
                    |_: &f64, arguments: &[Value]| {
                        let values: Vec<f64> = numbers(arguments).unwrap();
                        let share: f64 = values[2] / 100.0;
                        Ok(Value::Float(values[0] * share + values[1] * (1.0 - share)))
                    },
                )
                .unwrap();
            registry
                .register("fail", signature(&[], HostType::Float64), |_: &f64, _: &[Value]| {
                    Err(HostError::new("unavailable"))
                })
                .unwrap();
            registry
        }

        const DECLARATIONS: &str = "(function-host gravity () Float64) (function-host halve ((x Float64)) Float64) \
             (function-host blend ((a Float64) (b Float64) (percent Int64)) Float64) \
             (function-host fail () Float64)";

        fn run(body: &str, context: f64) -> Result<Value, VmError> {
            run_with_hosts(
                &format!("{DECLARATIONS} (function main () Float64 {body})"),
                &registry(),
                &context,
            )
        }

        #[test]
        fn test_calls_with_zero_one_and_many_arguments() {
            assert_eq!(run("(gravity)", 9.5), Ok(Value::Float(9.5)));
            assert_eq!(run("(halve 5.0f64)", 0.0), Ok(Value::Float(2.5)));
            assert_eq!(run("(blend 10.0f64 20.0f64 25i64)", 0.0), Ok(Value::Float(17.5)));
        }

        #[test]
        fn test_calls_nest_and_mix_with_other_expressions() {
            assert_eq!(run("(+ (halve (halve 8.0f64)) (gravity))", 1.0), Ok(Value::Float(3.0)));
            assert_eq!(
                run(
                    "(let ((x (halve 4.0f64))) (if (< x 3.0f64) (blend x (gravity) 50i64) 0.0f64))",
                    4.0
                ),
                Ok(Value::Float(3.0))
            );
        }

        #[test]
        fn test_host_function_called_from_a_function_and_a_loop() {
            let source: String = format!(
                "{DECLARATIONS} (function shrink ((x Float64)) Float64 (halve x)) \
                 (function main () Float64 (fold + 0.0f64 (map shrink (list 2.0f64 4.0f64))))"
            );
            assert_eq!(run_with_hosts(&source, &registry(), &0.0), Ok(Value::Float(3.0)));
        }

        #[test]
        fn test_failure_of_a_host_function_is_a_runtime_error() {
            assert_eq!(
                run("(+ 1.0f64 (fail))", 0.0),
                Err(VmError::HostFailure {
                    function: SmolStr::new("fail"),
                    message: SmolStr::new("unavailable"),
                })
            );
        }

        #[test]
        fn test_a_host_function_gets_one_entry_however_often_it_is_called() {
            let program: Program = compile(&format!(
                "{DECLARATIONS} (function main () Float64 (+ (halve 1.0f64) (+ (gravity) (halve 2.0f64))))"
            ));
            assert_eq!(
                program.host_functions(),
                &[
                    HostFunctionEntry::new(
                        SmolStr::new("halve"),
                        signature(&[HostType::Float64], HostType::Float64)
                    ),
                    HostFunctionEntry::new(SmolStr::new("gravity"), signature(&[], HostType::Float64))
                ]
            );
            let calls: usize = program
                .instructions()
                .iter()
                .filter(|instruction: &&OpCode| matches!(instruction, OpCode::CallHost(_)))
                .count();
            assert_eq!(calls, 3);
        }

        #[test]
        fn test_declared_but_uncalled_host_functions_are_not_needed() {
            let program: Program = compile(&format!("{DECLARATIONS} (function main () Int32 1i32)"));
            assert!(program.host_functions().is_empty());
            assert_eq!(CarbideVm::new().execute(&program), Ok(Value::Int(1)));
        }

        #[test]
        fn test_running_without_the_host_function_fails_before_the_program_starts() {
            let program: Program = compile(&format!("{DECLARATIONS} (function main () Float64 (gravity))"));
            assert_eq!(
                CarbideVm::new().execute(&program),
                Err(VmError::UnboundHostFunction(SmolStr::new("gravity")))
            );
        }

        #[test]
        fn test_the_stack_bounds_cover_the_arguments_of_a_host_call() {
            let program: Program = compile(&format!(
                "{DECLARATIONS} (function main () Float64 (blend 1.0f64 (blend 2.0f64 3.0f64 4i64) 5i64))"
            ));
            // The outer call holds one argument below the three of the inner call.
            assert_eq!(program.max_stack_size(), 4);
        }

        #[test]
        fn test_host_functions_in_map_and_fold() {
            let source: String = format!(
                "{DECLARATIONS} (function-host weigh ((total Float64) (key Int64) (value Float64)) Float64) \
                 (function main () Float64 \
                   (+ (fold blend-pair 0.0f64 (map halve (list 2.0f64 4.0f64))) \
                      (fold weigh 0.0f64 (insert (empty (Map Int64 Float64)) 3i64 5.0f64))))
                 (function-host blend-pair ((a Float64) (b Float64)) Float64)"
            );
            let mut registry: HostRegistry<f64> = registry();
            registry
                .register(
                    "blend-pair",
                    signature(&[HostType::Float64, HostType::Float64], HostType::Float64),
                    |_: &f64, arguments: &[Value]| Ok(Value::Float(numbers(arguments).unwrap().iter().sum())),
                )
                .unwrap();
            registry
                .register(
                    "weigh",
                    signature(
                        &[HostType::Float64, HostType::Int64, HostType::Float64],
                        HostType::Float64,
                    ),
                    |_: &f64, arguments: &[Value]| {
                        let values: Vec<f64> = numbers(arguments).unwrap();
                        Ok(Value::Float(values[0] + values[1] * values[2]))
                    },
                )
                .unwrap();
            assert_eq!(run_with_hosts(&source, &registry, &0.0), Ok(Value::Float(3.0 + 15.0)));
            let program: Program = compile(&source);
            let names: Vec<&str> = program
                .host_functions()
                .iter()
                .map(|entry: &HostFunctionEntry| entry.name().as_str())
                .collect();
            assert_eq!(names, vec!["halve", "blend-pair", "weigh"]);
            let counts: Vec<usize> = program
                .host_functions()
                .iter()
                .map(HostFunctionEntry::parameter_count)
                .collect();
            assert_eq!(counts, vec![1, 2, 3]);
        }

        #[test]
        fn test_the_signature_of_an_entry_has_the_types_of_the_declared_types() {
            let program: Program = compile(
                "(new-type Meters Float64) (new-type Distance Meters) \
                 (function-host probe ((a Meters) (b Distance) (c Bool) (d Char) (e String) (f Int128) (g Word128) \
                   (h ())) Meters) \
                 (function relay ((a Meters) (b Distance) (c Bool) (d Char) (e String) (f Int128) (g Word128) \
                   (h ())) Meters (probe a b c d e f g h)) \
                 (function main () Int32 1i32)",
            );
            let expected: Vec<HostType> = vec![
                HostType::Float64,
                HostType::Float64,
                HostType::Bool,
                HostType::Char,
                HostType::String,
                HostType::Int128,
                HostType::Word128,
                HostType::Unit,
            ];
            let entry: &HostFunctionEntry = &program.host_functions()[0];
            assert_eq!(entry.signature().parameter_types(), expected.as_slice());
            assert_eq!(entry.signature().return_type(), HostType::Float64);
        }

        #[test]
        fn test_the_signature_of_an_entry_keeps_the_width_of_numbers() {
            let program: Program = compile(
                "(function-host widths ((a Int8) (b Int16) (c Int32) (d Int64) (e Word8) (f Word16) (g Word32) \
                   (h Word64) (i Float64)) Float32) \
                 (function relay ((a Int8) (b Int16) (c Int32) (d Int64) (e Word8) (f Word16) (g Word32) \
                   (h Word64) (i Float64)) Float32 (widths a b c d e f g h i)) \
                 (function main () Int32 1i32)",
            );
            let expected: Vec<HostType> = vec![
                HostType::Int8,
                HostType::Int16,
                HostType::Int32,
                HostType::Int64,
                HostType::Word8,
                HostType::Word16,
                HostType::Word32,
                HostType::Word64,
                HostType::Float64,
            ];
            let signature: &HostSignature = program.host_functions()[0].signature();
            assert_eq!(signature.parameter_types(), expected.as_slice());
            assert_eq!(signature.return_type(), HostType::Float32);
        }

        #[test]
        fn test_a_registry_with_another_signature_is_refused() {
            let source: String = format!("{DECLARATIONS} (function main () Float64 (halve 1.0f64))");
            let program: Program = compile(&source);
            let halve = |_: &f64, _: &[Value]| Ok(Value::Float(0.5));
            let mut refusing: HostRegistry<f64> = HostRegistry::new();
            refusing
                .register("halve", signature(&[HostType::Int64], HostType::Float64), halve)
                .unwrap();
            assert_eq!(
                refusing.bind(&program).err(),
                Some(VmError::HostSignatureMismatch(SmolStr::new("halve")))
            );
            let mut accepting: HostRegistry<f64> = HostRegistry::new();
            accepting
                .register("halve", signature(&[HostType::Float64], HostType::Float64), halve)
                .unwrap();
            assert_eq!(run_with_hosts(&source, &accepting, &0.0), Ok(Value::Float(0.5)));
        }
    }
}

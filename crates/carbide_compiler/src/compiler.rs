use crate::error::CompileError;
use crate::function_compiler::FunctionCompiler;
use carbide_ast::FunctionDefinition;
use carbide_checker::Module;
use carbide_types::{Arity, FunctionName};
use carbide_vm::{FunctionIndex, Program, ProgramBuilder};
use std::collections::HashMap;

/// Compiles a checked `Module` to a `Program`.
pub struct Compiler;

impl Compiler {
    /// Compiles every function of `module` to a program that runs the function `entry_name`.
    ///
    /// # Errors
    ///
    /// If there is no function of that name, or if it has parameters.
    pub fn compile(module: &Module, entry_name: &FunctionName) -> Result<Program, CompileError> {
        let entry: &FunctionDefinition = module
            .function(entry_name)
            .ok_or_else(|| CompileError::EntryFunctionNotFound(entry_name.clone()))?;
        if !entry.signature().parameters().is_empty() {
            return Err(CompileError::EntryFunctionHasParameters {
                name: entry_name.clone(),
                parameter_count: Arity::of(entry.signature().parameters().len()),
            });
        }
        let mut program: ProgramBuilder = ProgramBuilder::new();
        let compiled: HashMap<&FunctionName, FunctionIndex> = Compiler::compile_functions(module, &mut program);
        Ok(program.finish(compiled[entry_name]))
    }

    /// Appends the instructions of every function of `module` to `program`, and gives the functions by name.
    pub(crate) fn compile_functions<'module>(
        module: &'module Module,
        program: &mut ProgramBuilder,
    ) -> HashMap<&'module FunctionName, FunctionIndex> {
        let mut compiled: HashMap<&FunctionName, FunctionIndex> = HashMap::new();
        // A function only calls the ones before it, so what a call needs is known when the call is compiled.
        for function in module.functions() {
            let function_index: FunctionIndex = FunctionCompiler::compile(module, &compiled, program, function);
            compiled.insert(function.name(), function_index);
        }
        compiled
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use carbide_ast::{MatchPattern, MatchPatternRef, NodeKind};
    use carbide_checker::Checker;
    use carbide_parser::DefinitionTree;
    use carbide_types::{Span, VariantIndex};
    use carbide_vm::ValueLimit;
    use carbide_vm::{CarbideVm, ExecutionError, OpCode, StackLimit, Value, VmError};

    impl Compiler {
        pub(crate) fn check(source: &str) -> Module {
            Checker::check(&DefinitionTree::parse(source).unwrap()).expect(source)
        }

        fn compile_entry(source: &str, entry_name: &str) -> Result<Program, CompileError> {
            Compiler::compile(&Compiler::check(source), &FunctionName::new(entry_name).unwrap())
        }

        fn compile_main(source: &str) -> Program {
            Compiler::compile_entry(source, "main").unwrap()
        }

        /// Compiles and runs `main`. The VM asserts in debug builds that neither stack outgrows its limit.
        fn run(source: &str) -> Result<Value, VmError> {
            CarbideVm::new()
                .execute(&Compiler::compile_main(source))
                .map_err(|failure: ExecutionError| failure.kind())
        }

        /// The result of a program that must succeed, given what `main` returns and its body.
        fn evaluate(return_type: &str, body: &str) -> Value {
            Compiler::run(&format!("(function main () {return_type} {body})")).expect(body)
        }

        fn evaluate_with_types(return_type: &str, body: &str) -> Value {
            Compiler::run(&format!("{TYPES} (function main () {return_type} {body})")).expect(body)
        }

        fn structure_of(fields: Vec<Value>) -> Value {
            Value::Struct(fields.into_iter().collect())
        }

        /// The value of the variant at `position` of its enum.
        fn variant_at(position: u16, payload: Vec<Value>) -> Value {
            Value::Enum {
                variant_index: VariantIndex::at(position),
                payload: payload.into_iter().collect(),
            }
        }

        /// The nodes of the bodies of `module` together with those of their patterns.
        fn node_count(module: &Module) -> usize {
            let mut count: usize = 0;
            for function in module.functions() {
                for node in function.body().node_refs() {
                    count += 1;
                    if let NodeKind::Match(patterns) = node.kind() {
                        let mut pending: Vec<MatchPatternRef<'_>> = patterns.iter().map(MatchPattern::root).collect();
                        while let Some(pattern) = pending.pop() {
                            count += 1;
                            pending.extend(pattern.children());
                        }
                    }
                }
            }
            count
        }
    }

    const TYPES: &str = "(enum Shape (Circle Float64) (Rectangle Float64 Float64) (Dot)) \
                         (struct Point (x Float64) (y Float64)) (struct Line (start Point) (end Point)) \
                         (struct Empty) (new-type Meters Float64) (new-type Distance Meters)";

    #[test]
    fn test_entry_function_must_exist_and_take_no_parameters() {
        for source in ["", "(function other () Int32 1i32)"] {
            assert_eq!(
                Compiler::compile_entry(source, "main").unwrap_err().to_string(),
                "The program has no function `main` to run"
            );
        }
        assert_eq!(
            Compiler::compile_entry("(function main ((x Int32) (y Int32)) Int32 x)", "main")
                .unwrap_err()
                .to_string(),
            "The function `main` cannot be run, because it takes parameters (2)"
        );
    }

    #[test]
    fn test_any_function_without_parameters_can_be_run() {
        let source: &str = "(function one () Int32 1i32) (function two () Int32 2i32)";
        for (name, expected) in [("one", 1), ("two", 2)] {
            let program: Program = Compiler::compile_entry(source, name).unwrap();
            assert_eq!(CarbideVm::new().execute(&program), Ok(Value::Int(expected)));
        }
    }

    #[test]
    fn test_literals_of_every_type() {
        let cases: [(&str, &str, Value); 16] = [
            ("Void", "()", Value::Void),
            ("Bool", "true", Value::Bool(true)),
            ("Int8", "-8i8", Value::Int(-8)),
            ("Int16", "-16i16", Value::Int(-16)),
            ("Int32", "-32i32", Value::Int(-32)),
            ("Int64", "-64i64", Value::Int(-64)),
            ("Int128", "-128i128", Value::Int128(-128)),
            ("Word8", "8u8", Value::UInt(8)),
            ("Word16", "16u16", Value::UInt(16)),
            ("Word32", "32u32", Value::UInt(32)),
            ("Word64", "64u64", Value::UInt(64)),
            ("Word128", "128u128", Value::UInt128(128)),
            ("Float32", "1.5f32", Value::float(1.5)),
            ("Float64", "2.5f64", Value::float(2.5)),
            ("Char", "'x'", Value::Char('x')),
            ("String", "\"hello\"", Value::String("hello".into())),
        ];
        for (return_type, body, expected) in cases {
            assert_eq!(Compiler::evaluate(return_type, body), expected, "{body}");
        }
    }

    #[test]
    fn test_arithmetic() {
        assert_eq!(
            Compiler::evaluate("Int32", "(- (* 6i32 7i32) (+ 1i32 (- 10i32 (* 2i32 3i32))))"),
            Value::Int(37)
        );
        assert_eq!(Compiler::evaluate("Int32", "(% (/ -9i32 2i32) 3i32)"), Value::Int(-1));
        assert_eq!(
            Compiler::evaluate("Float64", "(sqrt (/ 32.0f64 2.0f64))"),
            Value::float(4.0)
        );
        assert_eq!(
            Compiler::evaluate("Float32", "(+ 0.1f32 0.2f32)"),
            Value::float(f64::from(0.1_f32 + 0.2_f32))
        );
    }

    #[test]
    fn test_no_value_holds_more_than_the_limit() {
        // A list of `2^doublings` elements.
        let doubled = |doublings: u32| {
            (0..doublings).fold(String::from("(list 1i32)"), |list: String, _: u32| {
                format!("(twice {list})")
            })
        };
        let run = |return_type: &str, body: &str| {
            Compiler::run(&format!(
                "(struct Box (items (List Int32)))
                 (function twice ((x (List Int32))) (List Int32) (List::concat x x))
                 (function main () {return_type} {body})"
            ))
            .map(|_: Value| ())
        };
        let largest: String = doubled(24);
        assert_eq!(run("(List Int32)", &largest), Ok(()));
        for (return_type, body) in [
            ("(List Int32)", doubled(25)),
            ("Box", format!("(Box {largest})")),
            ("(Option (List Int32))", format!("(Option::Some {largest})")),
            ("(List (List Int32))", format!("(list {largest})")),
        ] {
            assert_eq!(
                run(return_type, &body),
                Err(VmError::ValueTooLarge(ValueLimit::default())),
                "{return_type}"
            );
        }
    }

    #[test]
    fn test_there_is_only_one_zero() {
        for (return_type, body) in [
            ("Float32", "(/ 1.0f32 -0.0f32)"),
            ("Float64", "(/ 1.0f64 -0.0f64)"),
            ("Float64", "(/ 1.0f64 (* -1.0f64 0.0f64))"),
            ("Float64", "(/ 1.0f64 (sqrt -0.0f64))"),
            // Too small to be told apart from zero.
            ("Float64", "(/ 1.0f64 (* -1e-200f64 1e-200f64))"),
        ] {
            assert_eq!(
                Compiler::evaluate(return_type, body),
                Value::float(f64::INFINITY),
                "{body}"
            );
        }
    }

    #[test]
    fn test_comparisons_and_logic() {
        let cases: [(&str, bool); 8] = [
            ("(< 1i32 2i32)", true),
            ("(>= 2.0f64 2.5f64)", false),
            ("(< 'a' 'b')", true),
            ("(== \"a\" \"a\")", true),
            ("(!= () ())", false),
            ("(xor true (and true false))", true),
            ("(or false (not true))", false),
            ("(not (and (or false true) (not false)))", false),
        ];
        for (body, expected) in cases {
            assert_eq!(Compiler::evaluate("Bool", body), Value::Bool(expected), "{body}");
        }
    }

    #[test]
    fn test_and_and_or_evaluate_the_second_operand_only_if_it_is_needed() {
        for (left, right) in [(false, false), (false, true), (true, false), (true, true)] {
            for (name, expected) in [("and", left && right), ("or", left || right)] {
                let body: String = format!("({name} {left} {right})");
                assert_eq!(Compiler::evaluate("Bool", &body), Value::Bool(expected), "{body}");
            }
        }
        let failing: &str = "(== (/ 1i32 0i32) 0i32)";
        assert_eq!(
            Compiler::evaluate("Bool", &format!("(and false {failing})")),
            Value::Bool(false)
        );
        assert_eq!(
            Compiler::evaluate("Bool", &format!("(or true {failing})")),
            Value::Bool(true)
        );
        for body in [format!("(and true {failing})"), format!("(or false {failing})")] {
            let source: String = format!("(function main () Bool {body})");
            assert_eq!(Compiler::run(&source), Err(VmError::DivideByZero), "{body}");
        }
        let nested: &str = "(and (or false (and true true)) (or (and false true) (not false)))";
        assert_eq!(Compiler::evaluate("Bool", nested), Value::Bool(true));
    }

    #[test]
    fn test_arithmetic_errors_stop_the_program() {
        let cases: [(&str, &str, VmError); 5] = [
            ("Int32", "(/ 1i32 0i32)", VmError::DivideByZero),
            ("Word64", "(% 1u64 0u64)", VmError::DivideByZero),
            ("Float64", "(sqrt -1.0f64)", VmError::NegativeSquareRoot),
            ("Int8", "(+ 127i8 1i8)", VmError::IntegerOverflow),
            ("Int32", "(* 65536i32 65536i32)", VmError::IntegerOverflow),
        ];
        for (return_type, body, expected) in cases {
            let source: String = format!("(function main () {return_type} {body})");
            assert_eq!(Compiler::run(&source), Err(expected), "{body}");
        }
        let in_a_callee: &str = "(function fail ((x Int32)) Int32 (/ x 0i32)) \
                                 (function middle ((x Int32)) Int32 (+ 1i32 (fail x))) \
                                 (function main () Int32 (+ 1i32 (middle 5i32)))";
        assert_eq!(Compiler::run(in_a_callee), Err(VmError::DivideByZero));
    }

    #[test]
    fn test_a_failure_is_found_in_the_source_text() {
        let cases: [(&str, &str, &str); 4] = [
            ("(function main () Int32\n  (+ 1i32 (/ 1i32 0i32)))", "main", "2:11"),
            (
                "(function root ((x Float64)) Float64\n  (sqrt x))\n(function main () Float64 (root -1.0f64))",
                "root",
                "2:3",
            ),
            // Instructions that cannot fail come before and after, in this function and in others.
            (
                "(function one () Int8 1i8)\n\
                 (function main () Int8 (let ((a (+ (one) 1i8)))\n  (* a 100i8)))\n\
                 (function unused () Int8 (+ 1i8 1i8))",
                "main",
                "3:3",
            ),
            // Every `let` of a binding list is one node each, ahead of the failing one.
            (
                "(function main () Int32 (let ((a 1i32) (b 2i32))\n (let ((c 0i32)) (% (+ a b) c))))",
                "main",
                "2:18",
            ),
        ];
        for (source, function, position) in cases {
            let module: Module = Compiler::check(source);
            let program: Program = Compiler::compile(&module, &FunctionName::new("main").unwrap()).unwrap();
            let failure: ExecutionError = CarbideVm::new().execute(&program).unwrap_err();
            assert_eq!(failure.location().function().as_str(), function, "{source}");
            let span: Span = module.source_map().span_of(failure.location()).unwrap();
            assert_eq!(span.to_string(), position, "{source}");
        }
    }

    #[test]
    fn test_if_evaluates_one_branch() {
        assert_eq!(
            Compiler::evaluate("Int32", "(if true 1i32 (/ 1i32 0i32))"),
            Value::Int(1)
        );
        assert_eq!(
            Compiler::evaluate("Int32", "(if false (/ 1i32 0i32) 2i32)"),
            Value::Int(2)
        );
        assert_eq!(
            Compiler::evaluate("Int32", "(+ 10i32 (+ (if true 1i32 2i32) (if false 3i32 4i32)))"),
            Value::Int(15)
        );
        let table: [(bool, bool, i64); 4] = [(true, true, 1), (true, false, 4), (false, true, 3), (false, false, 2)];
        for (first, second, expected) in table {
            let body: String =
                format!("(if (if {first} {second} (not {second})) (if {first} 1i32 2i32) (if {second} 3i32 4i32))");
            assert_eq!(
                Compiler::evaluate("Int32", &body),
                Value::Int(expected),
                "{first} {second}"
            );
        }
    }

    #[test]
    fn test_let_with_one_and_many_bindings() {
        assert_eq!(Compiler::evaluate("Int32", "(let ((x 5i32)) (* x x))"), Value::Int(25));
        assert_eq!(
            Compiler::evaluate("Int32", "(let ((a 1i32) (b 2i32) (c 3i32)) (- c (- b a)))"),
            Value::Int(2)
        );
        assert_eq!(
            Compiler::evaluate(
                "Int32",
                "(let ((a 1i32)) (let ((b (+ a 1i32))) (let ((c (+ b 1i32))) (+ a (+ b c)))))"
            ),
            Value::Int(6)
        );
        assert_eq!(
            Compiler::evaluate(
                "Int32",
                "(+ (let ((x 1i32)) x) (let ((y 2i32)) (+ y (let ((z 3i32)) z))))"
            ),
            Value::Int(6)
        );
    }

    #[test]
    fn test_the_value_of_a_variable_can_use_its_name_for_another() {
        let cases: [(&str, i64); 2] = [
            ("(let ((a (let ((a 1i32)) (+ a 1i32)))) (* a 10i32))", 20),
            ("(let ((a (match 2i32 (a (+ a 1i32))))) (* a 10i32))", 30),
        ];
        for (body, expected) in cases {
            assert_eq!(Compiler::evaluate("Int32", body), Value::Int(expected), "{body}");
        }
    }

    #[test]
    fn test_calls_with_zero_one_and_many_arguments() {
        let source: &str = "(function zero () Int32 7i32) \
                            (function one ((x Int32)) Int32 (+ x 1i32)) \
                            (function many ((a Int32) (b Int32) (c Int32)) Int32 (- a (- b c))) \
                            (function main () Int32 (+ (zero) (+ (one 1i32) (many 10i32 4i32 1i32))))";
        assert_eq!(Compiler::run(source), Ok(Value::Int(7 + 2 + 7)));
    }

    #[test]
    fn test_nested_calls_keep_the_variables_of_the_caller() {
        let source: &str = "(function double ((x Int32)) Int32 (let ((twice (* x 2i32))) twice)) \
                            (function main () Int32 \
                              (let ((a 1i32) (b 10i32)) (+ a (+ (double (double b)) (+ b (double a))))))";
        assert_eq!(Compiler::run(source), Ok(Value::Int(1 + 40 + 10 + 2)));
        let mut doubling: String = String::from("(function f0 () Int32 1i32)");
        for index in 1..=10 {
            doubling.push_str(&format!("(function f{index} () Int32 (+ (f{0}) (f{0})))", index - 1));
        }
        doubling.push_str("(function main () Int32 (f10))");
        assert_eq!(Compiler::run(&doubling), Ok(Value::Int(1024)));
    }

    #[test]
    fn test_structs_with_zero_one_and_many_fields() {
        assert_eq!(
            Compiler::evaluate_with_types("Empty", "Empty"),
            Compiler::structure_of(Vec::new())
        );
        assert_eq!(
            Compiler::run("(struct Single (value Int32)) (function main () Single (Single 4i32))"),
            Ok(Compiler::structure_of(vec![Value::Int(4)]))
        );
        assert_eq!(
            Compiler::evaluate_with_types("Point", "(Point 1.0f64 2.0f64)"),
            Compiler::structure_of(vec![Value::float(1.0), Value::float(2.0)])
        );
    }

    #[test]
    fn test_field_access_at_each_depth() {
        let body: fn(&str) -> String =
            |access: &str| format!("(let ((line (Line (Point 1.0f64 2.0f64) (Point 3.0f64 4.0f64)))) {access})");
        for (access, expected) in [("line.start.x", 1.0), ("line.start.y", 2.0), ("line.end.x", 3.0)] {
            assert_eq!(
                Compiler::evaluate_with_types("Float64", &body(access)),
                Value::float(expected)
            );
        }
        assert_eq!(
            Compiler::evaluate_with_types("Point", &body("line.end")),
            Compiler::structure_of(vec![Value::float(3.0), Value::float(4.0)])
        );
    }

    #[test]
    fn test_new_types_are_stored_as_the_values_that_they_wrap() {
        assert_eq!(
            Compiler::evaluate_with_types("Distance", "(Distance (Meters 2.5f64))"),
            Value::float(2.5)
        );
        assert_eq!(
            Compiler::evaluate_with_types(
                "Float64",
                "(match (Distance (Meters 1.5f64)) ((Distance (Meters value)) (+ value 1.0f64)))"
            ),
            Value::float(2.5)
        );
        assert_eq!(
            Compiler::evaluate_with_types("Meters", "(match (Distance (Meters 1.5f64)) ((Distance inner) inner))"),
            Value::float(1.5)
        );
    }

    #[test]
    fn test_enum_variants_with_zero_one_and_many_values() {
        let cases: [(&str, u16, Vec<Value>); 3] = [
            ("(Shape::Circle 1.0f64)", 0, vec![Value::float(1.0)]),
            (
                "(Shape::Rectangle 1.0f64 2.0f64)",
                1,
                vec![Value::float(1.0), Value::float(2.0)],
            ),
            ("Shape::Dot", 2, Vec::new()),
        ];
        for (body, position, payload) in cases {
            assert_eq!(
                Compiler::evaluate_with_types("Shape", body),
                Compiler::variant_at(position, payload)
            );
        }
    }

    #[test]
    fn test_match_selects_the_arm_of_each_variant() {
        let cases: [(&str, f64); 3] = [
            ("(Shape::Circle 3.0f64)", 9.0),
            ("(Shape::Rectangle 3.0f64 4.0f64)", 12.0),
            ("Shape::Dot", 0.0),
        ];
        for (shape, expected) in cases {
            let body: String = format!(
                "(match {shape} ((Shape::Circle radius) (* radius radius)) \
                 ((Shape::Rectangle width height) (* width height)) (Shape::Dot 0.0f64))"
            );
            assert_eq!(Compiler::evaluate_with_types("Float64", &body), Value::float(expected));
        }
    }

    #[test]
    fn test_match_arms_are_tried_in_order() {
        let body: fn(&str) -> String =
            |shape: &str| format!("(match {shape} ((Shape::Circle radius) 1i32) (other 2i32))");
        assert_eq!(
            Compiler::evaluate_with_types("Int32", &body("(Shape::Circle 1.0f64)")),
            Value::Int(1)
        );
        assert_eq!(
            Compiler::evaluate_with_types("Int32", &body("Shape::Dot")),
            Value::Int(2)
        );
    }

    #[test]
    fn test_match_with_one_arm() {
        assert_eq!(
            Compiler::evaluate("Int32", "(match 5i32 (value (+ value 1i32)))"),
            Value::Int(6)
        );
        assert_eq!(
            Compiler::evaluate_with_types("Float64", "(match Empty (Empty 1.0f64))"),
            Value::float(1.0)
        );
        assert_eq!(
            Compiler::evaluate_with_types(
                "Float64",
                "(match (Line (Point 1.0f64 2.0f64) (Point 3.0f64 4.0f64)) \
                 ((Line (Point a b) (Point c d)) (- (- d c) (- b a))))"
            ),
            Value::float(0.0)
        );
    }

    #[test]
    fn test_match_with_nested_patterns() {
        let source: &str = "(enum Maybe (Just Int32) (Nothing)) (struct Nil) (new-type Wrapped Maybe) \
                            (enum Pair (Both Maybe Wrapped Nil) (Neither)) \
                            (function describe ((pair Pair)) Int32 \
                              (match pair \
                                ((Pair::Both (Maybe::Just left) (Wrapped (Maybe::Just right)) Nil) (- left right)) \
                                ((Pair::Both (Maybe::Just left) (Wrapped Maybe::Nothing) Nil) left) \
                                ((Pair::Both Maybe::Nothing (Wrapped (Maybe::Just right)) unit) (- 0i32 right)) \
                                ((Pair::Both Maybe::Nothing (Wrapped Maybe::Nothing) Nil) 0i32) \
                                (Pair::Neither 99i32))) \
                            (function main () Int32 \
                              (+ (describe (Pair::Both (Maybe::Just 5i32) (Wrapped (Maybe::Just 2i32)) Nil)) \
                              (+ (describe (Pair::Both (Maybe::Just 10i32) (Wrapped Maybe::Nothing) Nil)) \
                              (+ (describe (Pair::Both Maybe::Nothing (Wrapped (Maybe::Just 1000i32)) Nil)) \
                              (+ (describe (Pair::Both Maybe::Nothing (Wrapped Maybe::Nothing) Nil)) \
                                 (describe Pair::Neither))))))";
        assert_eq!(Compiler::run(source), Ok(Value::Int(3 + 10 - 1000 + 99)));
    }

    #[test]
    fn test_matches_inside_matches_and_operands() {
        assert_eq!(
            Compiler::evaluate_with_types(
                "Float64",
                "(+ 1.0f64 (match (Shape::Circle 2.0f64) \
                   ((Shape::Circle r) (match Shape::Dot ((Shape::Circle inner) inner) (Shape::Dot r) \
                     ((Shape::Rectangle w h) w))) \
                   ((Shape::Rectangle w h) w) (Shape::Dot 0.0f64)))"
            ),
            Value::float(3.0)
        );
    }

    #[test]
    fn test_an_inner_match_leaves_the_variables_around_it_alone() {
        let cases: [(&str, i64); 3] = [
            ("(match 1i32 (outer (+ (match 2i32 (inner inner)) outer)))", 3),
            ("(let ((outer 1i32)) (+ (match 2i32 (inner inner)) outer))", 3),
            (
                "(match (Pair 1i32 2i32) ((Pair first second) \
                   (+ (match (Pair 10i32 20i32) ((Pair third fourth) (+ third fourth))) (- second first))))",
                31,
            ),
        ];
        for (body, expected) in cases {
            let source: String = format!("(struct Pair (left Int32) (right Int32)) (function main () Int32 {body})");
            assert_eq!(Compiler::run(&source), Ok(Value::Int(expected)), "{body}");
        }
    }

    #[test]
    fn test_stack_limits() {
        let cases: [(&str, usize, usize); 12] = [
            ("(function main () Int32 1i32)", 1, 1),
            ("(function main () Int32 (+ 1i32 (+ 2i32 3i32)))", 3, 1),
            ("(function main () Int32 (let ((x 1i32)) (+ x x)))", 3, 1),
            // Variables of scopes that do not overlap share a slot.
            (
                "(function main () Int32 (+ (let ((x 1i32)) x) (let ((y 2i32)) y)))",
                3,
                1,
            ),
            ("(function f () Int32 1i32) (function main () Int32 (f))", 1, 2),
            (
                "(function f ((x Int32)) Int32 x) (function main () Int32 (+ 1i32 (f 2i32)))",
                3,
                2,
            ),
            // The deepest chain of calls and the largest need for values are not those of the same call.
            (
                "(function wide () Int32 (+ 1i32 (+ 1i32 (+ 1i32 1i32)))) (function low () Int32 1i32) \
                 (function middle () Int32 (low)) (function main () Int32 (+ (middle) (wide)))",
                5,
                3,
            ),
            // Only one branch of an `if` runs, so the values of the branches do not add up.
            (
                "(function main () Int32 (+ 1i32 (if true (+ 2i32 3i32) (+ 4i32 5i32))))",
                3,
                1,
            ),
            // Only one arm of a `match` runs, so the values of the arms do not add up.
            (
                "(enum T (A) (B) (C)) (function main () Int32 \
                   (match T::B (T::A (+ 1i32 2i32)) (T::B (+ 3i32 4i32)) (T::C (+ 5i32 6i32))))",
                3,
                1,
            ),
            // The variables of the arms of a `match` share a slot.
            (
                "(enum P (L Int32) (R Int32)) (function main () Int32 (match (P::L 1i32) ((P::L a) a) ((P::R b) b)))",
                3,
                1,
            ),
            // Matches that do not overlap share their slots.
            (
                "(function main () Int32 (+ (match 1i32 (x x)) (match 2i32 (y y))))",
                3,
                1,
            ),
            // What is not called does not count.
            (
                "(function deep ((x Int32)) Int32 (+ x (+ x x))) (function main () Int32 1i32)",
                1,
                1,
            ),
        ];
        for (source, value_count, call_depth) in cases {
            let program: Program = Compiler::compile_main(source);
            assert_eq!(
                program.stack_limit(),
                StackLimit::new(value_count, call_depth),
                "{source}"
            );
            assert!(CarbideVm::new().execute(&program).is_ok(), "{source}");
        }
    }

    #[test]
    fn test_only_a_last_arm_that_tests_something_has_unreachable_code() {
        let count: fn(&str) -> usize = |source: &str| {
            Compiler::compile_main(source)
                .instructions()
                .iter()
                .filter(|instruction: &&OpCode| **instruction == OpCode::Unreachable)
                .count()
        };
        assert_eq!(count("(function main () Int32 (match true (value 1i32)))"), 0);
        assert_eq!(
            count("(enum Light (Red) (Green)) (function main () Int32 (match Light::Red (Light::Red 1i32) (Light::Green 2i32)))"),
            1
        );
    }

    #[test]
    fn test_there_are_at_most_four_instructions_for_each_node() {
        let sums: String = (0..100).fold(String::from("1i32"), |sum: String, _: i32| format!("(+ {sum} 1i32)"));
        // Every level of these patterns tests a variant and takes out its value, which is the most costly case.
        let mut nested: String = String::from("(enum E0 (A0) (B0))");
        let mut pattern: String = String::from("E0::A0");
        for level in 1..50 {
            nested.push_str(&format!("(enum E{level} (A{level} E{}) (B{level}))", level - 1));
            pattern = format!("(E{level}::A{level} {pattern})");
        }
        nested.push_str(&format!(
            "(function f ((value E49)) Int32 (match value ({pattern} 1i32) (other 2i32))) \
             (function main () Int32 (f E49::B49))"
        ));
        let conjunctions: String = (0..100).fold(String::from("true"), |all: String, _: i32| {
            format!("(and {all} (or false true))")
        });
        let sources: [String; 6] = [
            format!("(function main () Bool {conjunctions})"),
            format!("(function main () Int32 {sums})"),
            nested,
            format!("{TYPES} (function main () Int32 (match Shape::Dot (Shape::Dot 1i32) (other 2i32)))"),
            format!("{TYPES} (function main () Int32 (match true (value (if value 1i32 2i32))))"),
            String::from("(function f ((x Int32)) Int32 x) (function main () Int32 (f (f 1i32)))"),
        ];
        for source in sources {
            let module: Module = Compiler::check(&source);
            let limit: usize = 4 * Compiler::node_count(&module) + module.functions().len();
            let program: Program = Compiler::compile(&module, &FunctionName::new("main").unwrap()).unwrap();
            let instruction_count: usize = program.instructions().len();
            assert!(
                instruction_count <= limit,
                "{instruction_count} instructions, but the limit is {limit}"
            );
        }
    }

    #[test]
    fn test_a_map_or_fold_takes_at_most_eight_instructions() {
        let loops: String = (0..100).fold(String::from("(list true)"), |list: String, _: i32| {
            format!("(List::map not (List::map not {list}))")
        });
        let source: String = format!("(function main () Bool (List::fold and true {loops}))");
        let module: Module = Compiler::check(&source);
        let loop_count: usize = 201;
        let limit: usize = 4 * Compiler::node_count(&module) + 4 * loop_count + module.functions().len();
        let program: Program = Compiler::compile(&module, &FunctionName::new("main").unwrap()).unwrap();
        assert!(program.instructions().len() <= limit);
        assert_eq!(CarbideVm::new().execute(&program), Ok(Value::Bool(true)));
    }

    #[test]
    fn test_nested_patterns_match_only_their_own_value() {
        let source: fn(&str) -> String = |value: &str| {
            format!(
                "(enum Inner (A) (B)) (enum Middle (M Inner) (N)) (enum Outer (O Middle) (P)) \
                 (function main () Int32 (match {value} ((Outer::O (Middle::M Inner::A)) 1i32) (other 2i32)))"
            )
        };
        assert_eq!(
            Compiler::run(&source("(Outer::O (Middle::M Inner::A))")),
            Ok(Value::Int(1))
        );
        for value in ["(Outer::O (Middle::M Inner::B))", "(Outer::O Middle::N)", "Outer::P"] {
            assert_eq!(Compiler::run(&source(value)), Ok(Value::Int(2)), "{value}");
        }
    }

    #[test]
    fn test_deep_programs_are_compiled_and_run_without_recursion() {
        const LEVELS: usize = 100_000;
        let sum: String = format!("{}0i32{}", "(+ 1i32 ".repeat(LEVELS), ")".repeat(LEVELS));
        let conditions: String = format!("{}7i32{}", "(if true ".repeat(LEVELS), " 0i32)".repeat(LEVELS));
        let openings: String = (0..LEVELS)
            .map(|level: usize| format!("(match true (v{level} "))
            .collect();
        let matches: String = format!("{openings}7i32{}", "))".repeat(LEVELS));
        for (body, expected) in [(sum, LEVELS as i64), (conditions, 7), (matches, 7)] {
            assert_eq!(Compiler::evaluate("Int32", &body), Value::Int(expected));
        }
    }

    #[test]
    fn test_deeply_nested_types_and_patterns_need_no_recursion() {
        const LEVELS: usize = 100_000;
        let mut source: String = String::from("(struct S0 (value Int32))");
        let mut value: String = String::from("(S0 7i32)");
        let mut pattern: String = String::from("(S0 found)");
        for level in 1..LEVELS {
            source.push_str(&format!("(struct S{level} (value S{}))", level - 1));
            value = format!("(S{level} {value})");
            pattern = format!("(S{level} {pattern})");
        }
        source.push_str(&format!("(function main () Int32 (match {value} ({pattern} found)))"));
        assert_eq!(Compiler::run(&source), Ok(Value::Int(7)));
    }

    #[test]
    fn test_a_long_chain_of_calls() {
        const LENGTH: usize = 100_000;
        let mut source: String = String::from("(function f0 ((x Int32)) Int32 x)");
        for index in 1..LENGTH {
            source.push_str(&format!(
                "(function f{index} ((x Int32)) Int32 (f{} (+ x 1i32)))",
                index - 1
            ));
        }
        source.push_str(&format!("(function main () Int32 (f{} 0i32))", LENGTH - 1));
        let program: Program = Compiler::compile_main(&source);
        assert_eq!(program.stack_limit(), StackLimit::new(LENGTH + 1, LENGTH + 1));
        assert_eq!(CarbideVm::new().execute(&program), Ok(Value::Int(LENGTH as i64 - 1)));
    }

    #[test]
    fn test_collections_and_options_are_built() {
        let numbers = |numbers: &[i64]| Value::List(numbers.iter().copied().map(Value::Int).collect());
        assert_eq!(Compiler::evaluate("(List Int32)", "(list 1i32 2i32)"), numbers(&[1, 2]));
        assert_eq!(Compiler::evaluate("(List Int32)", "(empty (List Int32))"), numbers(&[]));
        assert_eq!(
            Compiler::evaluate("(Set Int32)", "(Set::insert (empty (Set Int32)) 1i32)"),
            Value::Set([Value::Int(1)].into_iter().collect())
        );
        assert_eq!(
            Compiler::evaluate("(Map Int32 Bool)", "(Map::insert (empty (Map Int32 Bool)) 1i32 true)"),
            Value::Map([(Value::Int(1), Value::Bool(true))].into_iter().collect())
        );
        assert_eq!(
            Compiler::evaluate("(Option Int32)", "(Option::Some 1i32)"),
            Value::some(Value::Int(1))
        );
        assert_eq!(
            Compiler::evaluate("(Option Int32)", "(Option::None Int32)"),
            Value::none()
        );
    }

    #[test]
    fn test_map_and_fold_apply_each_kind_of_function_to_every_element() {
        const FUNCTIONS: &str = "(function double ((x Int32)) Int32 (* x 2i32))
             (function entry ((sum Int32) (key Int32) (value Int32)) Int32 (+ (* sum 10i32) (+ key value)))";
        for (return_type, body, expected) in [
            (
                "(List Int32)",
                "(List::map double (empty (List Int32)))",
                "(empty (List Int32))",
            ),
            (
                "(List Int32)",
                "(List::map double (list 1i32 2i32))",
                "(list 2i32 4i32)",
            ),
            ("(List Bool)", "(List::map not (list true))", "(list false)"),
            (
                "(List Word64)",
                "(List::map List::size (list (list 1i32) (empty (List Int32))))",
                "(list 1u64 0u64)",
            ),
            ("Int32", "(List::fold - 10i32 (list 1i32 2i32))", "7i32"),
            (
                "Int32",
                "(Set::fold + 0i32 (Set::insert (empty (Set Int32)) 5i32))",
                "5i32",
            ),
            (
                "Int32",
                "(Map::fold entry 0i32 (Map::insert (Map::insert (empty (Map Int32 Int32)) 3i32 4i32) 1i32 2i32))",
                "37i32",
            ),
            (
                "(List Int32)",
                "(List::fold List::append (empty (List Int32)) (list 1i32))",
                "(list 1i32)",
            ),
            (
                "(Map Int32 Bool)",
                "(Map::fold Map::insert (empty (Map Int32 Bool)) (Map::insert (empty (Map Int32 Bool)) 1i32 true))",
                "(Map::insert (empty (Map Int32 Bool)) 1i32 true)",
            ),
            (
                "(List Int32)",
                "(let ((a 1i32)) (List::map double (List::map double (list a (List::fold + a (list a))))))",
                "(list 4i32 8i32)",
            ),
        ] {
            let source: String = format!("{FUNCTIONS} (function main () {return_type} {body})");
            let value: Value = Compiler::run(&source).expect(body);
            let expected: Value = Compiler::run(&format!("(function main () {return_type} {expected})")).expect(body);
            assert_eq!(value, expected, "{body}");
        }
    }

    #[test]
    fn test_a_map_over_many_elements_needs_no_more_stack() {
        let numbers: String = " 1i32".repeat(10_000);
        let source: String = format!(
            "(function same ((x Int32)) Int32 x) (function main () Int32 (List::fold + 0i32 (List::map same (list{numbers}))))"
        );
        assert_eq!(Compiler::run(&source), Ok(Value::Int(10_000)));
    }
}

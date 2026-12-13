use crate::call_graph::{CallGraph, CallSite};
use crate::error::CheckError;
use crate::expression::BodyChecker;
use crate::function_table::FunctionTable;
use crate::type_declarations::TypeDeclarations;
use crate::type_lookup::TypeLookup;
use carbide_ast::{FunctionDefinition, FunctionName, Module};
use carbide_parser::SyntaxTree;
use carbide_types::{TypeId, TypeRegistry};

/// Turns a syntax tree into a typed `Module`, or reports the first thing that is wrong with it.
pub struct Checker;

impl Checker {
    /// Resolves the names of `tree` and checks its types. The functions of the module keep the order of the
    /// source, and so do its type definitions.
    pub fn check(tree: &SyntaxTree) -> Result<Module, CheckError> {
        let registry: TypeRegistry = TypeRegistry::new();
        let defined_type_ids: Vec<TypeId> = TypeDeclarations::register(tree, &registry)?;
        let lookup: TypeLookup = TypeLookup::new(&registry);
        let function_table: FunctionTable = FunctionTable::collect(tree, lookup)?;
        let mut functions: Vec<FunctionDefinition> = Vec::new();
        let mut call_sites: Vec<CallSite> = Vec::new();
        for declaration in FunctionTable::declarations(tree) {
            let (definition, calls): (FunctionDefinition, Vec<CallSite>) =
                BodyChecker::check_function(declaration, lookup, &function_table)?.into_parts();
            functions.push(definition);
            call_sites.extend(calls);
        }
        let function_names: Vec<FunctionName> = functions
            .iter()
            .map(|function: &FunctionDefinition| function.name().clone())
            .collect();
        CallGraph::reject_cycles(&function_names, &call_sites)?;
        Ok(Module::new(registry, defined_type_ids, functions))
    }
}

#[cfg(test)]
mod tests {
    use crate::error::{CheckError, CheckErrorKind};
    use crate::test_support::{check_source, error_kind, module};
    use carbide_ast::{Callee, FunctionDefinition, Module, NodeKind};
    use carbide_types::TypeId;
    use smol_str::SmolStr;

    #[test]
    fn test_module_with_zero_definitions() {
        let empty: Module = module("");
        assert!(empty.functions().is_empty());
        assert!(empty.defined_type_ids().is_empty());
    }

    #[test]
    fn test_module_with_one_definition() {
        let only_type: Module = module("(struct Point (x Float64))");
        assert_eq!(only_type.defined_type_ids().len(), 1);
        assert!(only_type.functions().is_empty());
        let only_function: Module = module("(function main () Int32 42i32)");
        assert!(only_function.defined_type_ids().is_empty());
        assert_eq!(only_function.functions().len(), 1);
        assert_eq!(
            only_function.find_function("main").unwrap().return_type_id(),
            TypeId::I32
        );
    }

    #[test]
    fn test_module_with_many_definitions_keeps_source_order() {
        let source: &str = "(function second () Int32 (first)) (struct Point) (function first () Int32 1i32) \
                            (enum Shape (Dot)) (new-type Meters Float64) (function third () Int32 (second))";
        let checked: Module = module(source);
        let names: Vec<&str> = checked
            .functions()
            .iter()
            .map(|function: &FunctionDefinition| function.name().as_str())
            .collect();
        assert_eq!(names, vec!["second", "first", "third"]);
        let types: Vec<SmolStr> = checked
            .defined_type_ids()
            .iter()
            .map(|&type_id: &TypeId| checked.registry().type_name(type_id).unwrap())
            .collect();
        assert_eq!(types, vec!["Point", "Shape", "Meters"]);
    }

    #[test]
    fn test_functions_with_parameters_and_calls() {
        let checked: Module = module(
            "(function square ((value Float64)) Float64 (* value value)) \
             (function distance ((x Float64) (y Float64)) Float64 (sqrt (+ (square x) (square y)))) \
             (function main () Float64 (distance 3.0f64 4.0f64))",
        );
        let main: &FunctionDefinition = checked.find_function("main").unwrap();
        assert!(
            matches!(main.body().root().kind(), NodeKind::Call { callee: Callee::Function(function_name) } if function_name.as_str() == "distance")
        );
        assert_eq!(checked.find_function("distance").unwrap().parameters().len(), 2);
    }

    #[test]
    fn test_function_with_unit_result() {
        module("(function nothing ((ignored ())) () ())");
    }

    #[test]
    fn test_body_must_match_return_type() {
        let mismatch: CheckErrorKind = CheckErrorKind::TypeMismatch {
            expected: SmolStr::new("Int32"),
            found: SmolStr::new("Bool"),
        };
        assert_eq!(error_kind("(function main () Int32 true)"), mismatch);
    }

    #[test]
    fn test_call_errors() {
        let source: fn(&str) -> String =
            |body: &str| format!("(function takes ((a Int32) (b Bool)) Int32 a) (function main () Int32 {body})");
        assert_eq!(
            error_kind(&source("(takes missing true)")),
            CheckErrorKind::UnknownVariable("missing".into())
        );
        assert_eq!(
            error_kind(&source("(takes 1i32)")),
            CheckErrorKind::ArgumentCount {
                callee: SmolStr::new("takes"),
                expected: 2,
                found: 1
            }
        );
        assert_eq!(
            error_kind(&source("(takes 1i32 true 2i32)")),
            CheckErrorKind::ArgumentCount {
                callee: SmolStr::new("takes"),
                expected: 2,
                found: 3
            }
        );
        assert_eq!(
            error_kind(&source("(takes true 1i32)")),
            CheckErrorKind::TypeMismatch {
                expected: SmolStr::new("Int32"),
                found: SmolStr::new("Bool")
            }
        );
    }

    #[test]
    fn test_calls_may_refer_to_later_functions() {
        module("(function main () Int32 (later)) (function later () Int32 1i32)");
    }

    #[test]
    fn test_recursion_is_rejected() {
        let cycle: fn(&str) -> CheckErrorKind = |text: &str| CheckErrorKind::CallCycle {
            cycle: text.to_string(),
        };
        assert_eq!(error_kind("(function loop () Int32 (loop))"), cycle("`loop` -> `loop`"));
        assert_eq!(
            error_kind("(function ping () Int32 (pong)) (function pong () Int32 (ping))"),
            cycle("`ping` -> `pong` -> `ping`")
        );
        assert_eq!(
            error_kind(
                "(function a () Int32 (b)) (function b () Int32 (c)) (function c () Int32 (d)) \
                 (function d () Int32 (b))"
            ),
            cycle("`b` -> `c` -> `d` -> `b`")
        );
    }

    #[test]
    fn test_call_cycle_points_at_the_call_that_closes_it() {
        let error: CheckError = check_source("(function a () Int32 (b))\n(function b () Int32 (a))").unwrap_err();
        assert_eq!(error.span().start().line(), 2);
        assert_eq!(error.span().start().column(), 23);
    }

    #[test]
    fn test_shared_callees_are_not_cycles() {
        module(
            "(function leaf () Int32 1i32) (function left () Int32 (leaf)) (function right () Int32 (leaf)) \
             (function main () Int32 (+ (left) (right)))",
        );
    }

    #[test]
    fn test_function_errors_are_reported() {
        assert_eq!(
            error_kind("(function twice () Int32 1i32) (function twice () Int32 2i32)"),
            CheckErrorKind::DuplicateFunction("twice".into())
        );
    }

    #[test]
    fn test_errors_carry_locations() {
        let error: CheckError = check_source("(function main () Int32\n  (+ 1i32 missing))").unwrap_err();
        assert_eq!(error.kind(), &CheckErrorKind::UnknownVariable("missing".into()));
        assert_eq!(error.to_string(), "2:11: Variable `missing` is not defined");
    }

    #[test]
    fn test_the_first_error_is_reported() {
        let error: CheckError = check_source("(function a () Int32 true) (function b () Int32 false)").unwrap_err();
        assert_eq!(error.span().start().column(), 22);
    }

    #[test]
    fn test_type_errors_precede_function_errors() {
        assert_eq!(
            error_kind("(function main () Missing 1i32) (struct Point (x Missing))"),
            CheckErrorKind::UnknownType(SmolStr::new("Missing"))
        );
    }
}

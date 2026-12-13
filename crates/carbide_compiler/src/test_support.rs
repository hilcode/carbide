//! Helpers shared by the tests of the compiler: programs are written in `.cb` source.

use crate::compiler::Compiler;
use crate::error::CompileError;
use carbide_ast::Module;
use carbide_checker::Checker;
use carbide_parser::SyntaxTree;
use carbide_vm::{BoundProgram, CarbideVm, HostRegistry, Program, Value, VmError};

pub(crate) fn check(source: &str) -> Module {
    let tree: SyntaxTree = SyntaxTree::parse(source).unwrap();
    Checker::check(&tree).unwrap()
}

pub(crate) fn compile_entry(source: &str, entry_name: &str) -> Result<Program, CompileError> {
    Compiler::compile(&check(source), entry_name)
}

pub(crate) fn compile(source: &str) -> Program {
    compile_entry(source, "main").unwrap()
}

/// Compiles and runs `main`, and verifies that the stacks neither grew nor were larger than computed.
pub(crate) fn run(source: &str) -> Result<Value, VmError> {
    let program: Program = compile(source);
    let mut vm: CarbideVm = CarbideVm::new();
    vm.reserve_for(&program);
    let (stack_capacity, call_capacity): (usize, usize) = (vm.stack_capacity(), vm.call_capacity());
    let result: Result<Value, VmError> = vm.execute(&program);
    assert_eq!(vm.stack_capacity(), stack_capacity, "the operand stack grew");
    assert_eq!(vm.call_capacity(), call_capacity, "the call stack grew");
    result
}

/// Runs a program that must succeed, given the body of `main`, which returns `return_type`.
pub(crate) fn run_main(return_type: &str, body: &str) -> Value {
    run(&format!("(function main () {return_type} {body})")).unwrap()
}

/// Compiles and runs `main` of a program that calls host functions, which `registry` provides.
pub(crate) fn run_with_hosts<Context>(
    source: &str,
    registry: &HostRegistry<Context>,
    context: &Context,
) -> Result<Value, VmError> {
    let program: Program = compile(source);
    let bound: BoundProgram<'_, Context> = registry.bind(&program).unwrap();
    let mut vm: CarbideVm = CarbideVm::new();
    vm.reserve_for(&program);
    let (stack_capacity, call_capacity): (usize, usize) = (vm.stack_capacity(), vm.call_capacity());
    let result: Result<Value, VmError> = vm.execute_with_context(&bound, context);
    assert_eq!(vm.stack_capacity(), stack_capacity, "the operand stack grew");
    assert_eq!(vm.call_capacity(), call_capacity, "the call stack grew");
    result
}

use crate::arithmetic::Arithmetic;
use crate::collection::Collections;
use crate::error::VmError;
use crate::gas::Gas;
use crate::host::{BoundProgram, HostCalls, HostRegistry};
use crate::opcode::OpCode;
use crate::program::{FunctionEntry, Program};
use crate::value::Value;

use imbl::Vector;
use smallvec::SmallVec;
use std::sync::Arc;

/// One active function call.
#[derive(Debug, Clone, Copy)]
struct CallFrame {
    /// Where to continue in the caller once this call returns.
    return_address: usize,
    /// The position on the operand stack of the first local of the call.
    locals_base: usize,
}

/// What a run needs besides the VM itself.
struct Run<'run> {
    program: &'run Program,
    hosts: &'run dyn HostCalls,
}

/// Runs programs.
///
/// The operand stack holds the locals of every active call, each call's locals directly below its temporaries.
/// Both stacks are allocated to the sizes that the program declares before it starts and never grow while it runs.
/// A VM can run any number of programs one after the other, reusing its allocations.
///
/// A run may be given a gas limit (`execute_with_gas`): it ends with `VmError::GasExhausted` once it has taken that
/// many steps. Without a limit, a run takes as many as it needs.
#[derive(Debug)]
pub struct CarbideVm {
    stack: Vec<Value>,
    frames: Vec<CallFrame>,
    gas_limit: u64,
    gas_remaining: u64,
}

impl Default for CarbideVm {
    fn default() -> Self {
        Self {
            stack: Vec::new(),
            frames: Vec::new(),
            gas_limit: Gas::UNLIMITED.steps(),
            gas_remaining: Gas::UNLIMITED.steps(),
        }
    }
}

impl CarbideVm {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes room for the stacks of `program`. `execute` does this itself; calling it earlier moves the allocation
    /// out of the run.
    pub fn reserve_for(&mut self, program: &Program) {
        self.stack
            .reserve(program.max_stack_size().saturating_sub(self.stack.len()));
        self.frames
            .reserve(program.max_call_depth().saturating_sub(self.frames.len()));
    }

    /// The number of values that the operand stack can hold without growing.
    #[must_use]
    pub fn stack_capacity(&self) -> usize {
        self.stack.capacity()
    }

    /// The number of calls that the call stack can hold without growing.
    #[must_use]
    pub fn call_capacity(&self) -> usize {
        self.frames.capacity()
    }

    /// Calls the entry function of `program`, which takes no arguments, and returns its result. The program must not
    /// call host functions; use `execute_with_context` for one that does.
    pub fn execute(&mut self, program: &Program) -> Result<Value, VmError> {
        self.execute_with_gas(program, Gas::UNLIMITED)
    }

    /// Like `execute`, but fails with `VmError::GasExhausted` when the run would take more than `gas_limit` steps.
    pub fn execute_with_gas(&mut self, program: &Program, gas_limit: Gas) -> Result<Value, VmError> {
        let registry: HostRegistry<()> = HostRegistry::new();
        let bound: BoundProgram<'_, ()> = registry.bind(program)?;
        self.execute_with_context_and_gas(&bound, &(), gas_limit)
    }

    /// The gas that the last run spent, whether it succeeded or not. Zero before the first run.
    #[must_use]
    pub fn gas_used(&self) -> Gas {
        Gas::new(self.gas_limit - self.gas_remaining)
    }

    /// Like `execute`, for a program that may call host functions, which are bound to it and read `context`. The
    /// program cannot change the context.
    pub fn execute_with_context<Context>(
        &mut self,
        bound: &BoundProgram<'_, Context>,
        context: &Context,
    ) -> Result<Value, VmError> {
        self.execute_with_context_and_gas(bound, context, Gas::UNLIMITED)
    }

    /// Like `execute_with_context`, but fails with `VmError::GasExhausted` when the run would take more than
    /// `gas_limit` steps.
    pub fn execute_with_context_and_gas<Context>(
        &mut self,
        bound: &BoundProgram<'_, Context>,
        context: &Context,
        gas_limit: Gas,
    ) -> Result<Value, VmError> {
        let program: &Program = bound.program();
        self.stack.clear();
        self.frames.clear();
        self.gas_limit = gas_limit.steps();
        self.gas_remaining = gas_limit.steps();
        self.reserve_for(program);
        self.run(&Run {
            program,
            hosts: &bound.with_context(context),
        })
    }

    fn run(&mut self, run: &Run<'_>) -> Result<Value, VmError> {
        let program: &Program = run.program;
        let mut instruction_pointer: usize = self.enter(program.entry_function(), 0);
        loop {
            let instruction: OpCode = program.instructions()[instruction_pointer];
            instruction_pointer += 1;
            if let Some(result) = self.step(run, instruction, &mut instruction_pointer, 0)? {
                return Ok(result);
            }
        }
    }

    /// Calls a function of `program` whose arguments are on top of the stack, from within an instruction that
    /// repeats such calls, and returns its result. Everything the function leaves on the stack is removed again.
    fn call_nested(&mut self, run: &Run<'_>, callee: &FunctionEntry) -> Result<Value, VmError> {
        let calls_below: usize = self.frames.len();
        // The callee returns by leaving the frame that it was entered with, so there is no address to return to.
        let mut instruction_pointer: usize = self.enter(callee, 0);
        loop {
            let instruction: OpCode = run.program.instructions()[instruction_pointer];
            instruction_pointer += 1;
            if let Some(result) = self.step(run, instruction, &mut instruction_pointer, calls_below)? {
                return Ok(result);
            }
        }
    }

    /// Executes one instruction. Returns the result of the call that started with `calls_below` active calls once it
    /// returns, which for the entry function is the result of the program.
    fn step(
        &mut self,
        run: &Run<'_>,
        instruction: OpCode,
        instruction_pointer: &mut usize,
        calls_below: usize,
    ) -> Result<Option<Value>, VmError> {
        let program: &Program = run.program;
        self.spend_gas()?;
        match instruction {
            OpCode::PushConstant(index) => self.stack.push(program.constants()[index as usize].clone()),
            OpCode::GetLocal(slot) => self.get_local(slot),
            OpCode::SetLocal(slot) => self.set_local(slot),
            OpCode::CallFunction(index) => {
                let callee: &FunctionEntry = &program.functions()[index as usize];
                *instruction_pointer = self.enter(callee, *instruction_pointer);
            }
            OpCode::CallHost(index) => {
                let index: usize = index as usize;
                let first: usize = self.stack.len() - run.hosts.parameter_count(index);
                let result: Value = run.hosts.call(index, &self.stack[first..])?;
                self.stack.truncate(first);
                self.stack.push(result);
            }
            OpCode::CallUnary { operator, operand } => {
                let argument: Value = self.pop();
                let result: Value = Arithmetic::apply_unary(operator, operand, &argument)?;
                self.stack.push(result);
            }
            OpCode::CallBinary { operator, operand } => {
                let right: Value = self.pop();
                let left: Value = self.pop();
                let result: Value = Arithmetic::apply_binary(operator, operand, &left, &right)?;
                self.stack.push(result);
            }
            OpCode::BranchIfFalse(offset) => {
                if !self.pop().expect_bool() {
                    *instruction_pointer += offset as usize;
                }
            }
            OpCode::Jump(offset) => *instruction_pointer += offset as usize,
            OpCode::JumpUnlessVariant { variant_index, offset } => {
                if self.pop().variant_index() != variant_index {
                    *instruction_pointer += offset as usize;
                }
            }
            OpCode::MakeStruct(count) => {
                let fields: Arc<[Value]> = self.pop_values(count);
                self.stack.push(Value::Struct(fields));
            }
            OpCode::MakeEnum {
                variant_index,
                payload_count,
            } => {
                let payload: Arc<[Value]> = self.pop_values(payload_count);
                self.stack.push(Value::Enum { variant_index, payload });
            }
            OpCode::GetField(index) => {
                let instance: Value = self.pop();
                self.stack.push(instance.fields()[usize::from(index)].clone());
            }
            OpCode::CallCollection {
                operation,
                argument_count,
            } => {
                let first: usize = self.stack.len() - argument_count as usize;
                let arguments: SmallVec<[Value; 3]> = self.stack.drain(first..).collect();
                self.stack.push(Collections::apply(operation, arguments));
            }
            OpCode::MapFunction(index) => self.map_list(|vm: &mut Self, element: Value| {
                vm.stack.push(element);
                vm.call_nested(run, &program.functions()[index as usize])
            })?,
            OpCode::FoldFunction(index) => {
                let callee: &FunctionEntry = &program.functions()[index as usize];
                self.fold_collection(|vm: &mut Self, accumulator: Value, parts: &[Value]| {
                    vm.stack.push(accumulator);
                    vm.stack.extend(parts.iter().cloned());
                    vm.call_nested(run, callee)
                })?;
            }
            OpCode::MapHost(index) => {
                self.map_list(|_: &mut Self, element: Value| run.hosts.call(index as usize, &[element]))?
            }
            OpCode::FoldHost(index) => {
                let mut arguments: Vec<Value> = Vec::with_capacity(run.hosts.parameter_count(index as usize));
                self.fold_collection(|_: &mut Self, accumulator: Value, parts: &[Value]| {
                    arguments.clear();
                    arguments.push(accumulator);
                    arguments.extend(parts.iter().cloned());
                    run.hosts.call(index as usize, &arguments)
                })?;
            }
            OpCode::MapOperator { operator, operand } => {
                self.map_list(|_: &mut Self, element: Value| Arithmetic::apply_unary(operator, operand, &element))?
            }
            OpCode::FoldOperator { operator, operand } => {
                self.fold_collection(|_: &mut Self, accumulator: Value, parts: &[Value]| {
                    Arithmetic::apply_binary(operator, operand, &accumulator, &parts[0])
                })?;
            }
            OpCode::Return => return Ok(self.leave(instruction_pointer, calls_below)),
            OpCode::Unreachable => panic!("reached code that the checker proves unreachable"),
        }
        Ok(None)
    }

    /// Takes one step out of the gas limit.
    fn spend_gas(&mut self) -> Result<(), VmError> {
        self.gas_remaining = self.gas_remaining.checked_sub(1).ok_or(VmError::GasExhausted)?;
        Ok(())
    }

    /// Starts a call whose arguments are on top of the stack. Returns the address of its first instruction.
    fn enter(&mut self, callee: &FunctionEntry, return_address: usize) -> usize {
        let locals_base: usize = self.stack.len() - callee.parameter_count();
        self.frames.push(CallFrame {
            return_address,
            locals_base,
        });
        for _ in callee.parameter_count()..callee.local_count() {
            self.stack.push(Value::Unit);
        }
        callee.first_instruction()
    }

    /// Ends the current call, replacing its locals and temporaries by its result. Returns that result if the call
    /// was the one that started with `calls_below` active calls, and so has nobody to continue in.
    fn leave(&mut self, instruction_pointer: &mut usize, calls_below: usize) -> Option<Value> {
        let result: Value = self.pop();
        let frame: CallFrame = self.frames.pop().expect("a returning function has a call frame");
        self.stack.truncate(frame.locals_base);
        if self.frames.len() == calls_below {
            return Some(result);
        }
        self.stack.push(result);
        *instruction_pointer = frame.return_address;
        None
    }

    fn locals_base(&self) -> usize {
        self.frames
            .last()
            .expect("a running function has a call frame")
            .locals_base
    }

    fn get_local(&mut self, slot: u32) {
        let value: Value = self.stack[self.locals_base() + slot as usize].clone();
        self.stack.push(value);
    }

    fn set_local(&mut self, slot: u32) {
        let value: Value = self.pop();
        let position: usize = self.locals_base() + slot as usize;
        self.stack[position] = value;
    }

    /// Pops a list and pushes the list of what `transform` makes of each of its elements.
    fn map_list(
        &mut self,
        mut transform: impl FnMut(&mut Self, Value) -> Result<Value, VmError>,
    ) -> Result<(), VmError> {
        let Value::List(elements) = self.pop() else {
            panic!("`map` expects a list");
        };
        let mut transformed: Vector<Value> = Vector::new();
        for element in elements {
            self.spend_gas()?;
            transformed.push_back(transform(self, element)?);
        }
        self.stack.push(Value::List(transformed));
        Ok(())
    }

    /// Pops a collection and an initial value, and pushes what `combine` makes of the accumulated value and the parts
    /// of each element in turn: the element of a list or set, or the key and value of a map.
    fn fold_collection(
        &mut self,
        mut combine: impl FnMut(&mut Self, Value, &[Value]) -> Result<Value, VmError>,
    ) -> Result<(), VmError> {
        let collection: Value = self.pop();
        let mut accumulator: Value = self.pop();
        match collection {
            Value::List(elements) => {
                for element in elements {
                    self.spend_gas()?;
                    accumulator = combine(self, accumulator, &[element])?;
                }
            }
            Value::Set(elements) => {
                for element in elements {
                    self.spend_gas()?;
                    accumulator = combine(self, accumulator, &[element.into_value()])?;
                }
            }
            Value::Map(entries) => {
                for (key, value) in entries {
                    self.spend_gas()?;
                    accumulator = combine(self, accumulator, &[key.into_value(), value])?;
                }
            }
            other => panic!("`fold` expects a list, set, or map, found {other:?}"),
        }
        self.stack.push(accumulator);
        Ok(())
    }

    fn pop(&mut self) -> Value {
        self.stack.pop().expect("the operand stack is not empty")
    }

    /// Pops `count` values, which come out in the order in which they were pushed.
    fn pop_values(&mut self, count: u16) -> Arc<[Value]> {
        let first: usize = self.stack.len() - usize::from(count);
        self.stack.drain(first..).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::CarbideVm;
    use crate::error::VmError;
    use crate::gas::Gas;
    use crate::opcode::OpCode;
    use crate::ordered_value::OrderedValue;
    use crate::program::{FunctionEntry, Program};
    use crate::value::Value;
    use carbide_ast::{BinaryOperator, CollectionOperation, UnaryOperator};
    use carbide_types::{PrimitiveType, VariantIndex};

    /// A program of one function without parameters.
    fn single_function(
        instructions: Vec<OpCode>,
        constants: Vec<Value>,
        local_count: u32,
        max_stack_size: usize,
    ) -> Program {
        let functions: Vec<FunctionEntry> = vec![FunctionEntry::new(0, 0, local_count)];
        Program::new(instructions, constants, functions, 0, max_stack_size, 1)
    }

    fn run(program: &Program) -> Result<Value, VmError> {
        CarbideVm::new().execute(program)
    }

    #[test]
    fn test_returns_a_constant() {
        let program: Program =
            single_function(vec![OpCode::PushConstant(0), OpCode::Return], vec![Value::Int(7)], 0, 1);
        assert_eq!(run(&program), Ok(Value::Int(7)));
    }

    #[test]
    fn test_operator_calls_with_one_and_two_arguments() {
        let negate: Program = single_function(
            vec![
                OpCode::PushConstant(0),
                OpCode::CallUnary {
                    operator: UnaryOperator::Not,
                    operand: PrimitiveType::Bool,
                },
                OpCode::Return,
            ],
            vec![Value::Bool(true)],
            0,
            1,
        );
        assert_eq!(run(&negate), Ok(Value::Bool(false)));
        let subtract: Program = single_function(
            vec![
                OpCode::PushConstant(0),
                OpCode::PushConstant(1),
                OpCode::CallBinary {
                    operator: BinaryOperator::Subtract,
                    operand: PrimitiveType::I64,
                },
                OpCode::Return,
            ],
            vec![Value::Int(10), Value::Int(4)],
            0,
            2,
        );
        assert_eq!(run(&subtract), Ok(Value::Int(6)));
    }

    #[test]
    fn test_runtime_error_stops_execution() {
        let program: Program = single_function(
            vec![
                OpCode::PushConstant(0),
                OpCode::PushConstant(1),
                OpCode::CallBinary {
                    operator: BinaryOperator::Divide,
                    operand: PrimitiveType::I64,
                },
                OpCode::Return,
            ],
            vec![Value::Int(1), Value::Int(0)],
            0,
            2,
        );
        assert_eq!(run(&program), Err(VmError::DivideByZero));
    }

    #[test]
    fn test_locals_are_set_and_read() {
        let program: Program = single_function(
            vec![
                OpCode::PushConstant(0),
                OpCode::SetLocal(1),
                OpCode::GetLocal(1),
                OpCode::GetLocal(1),
                OpCode::MakeStruct(2),
                OpCode::Return,
            ],
            vec![Value::Char('x')],
            2,
            4,
        );
        assert_eq!(
            run(&program),
            Ok(Value::Struct(vec![Value::Char('x'), Value::Char('x')].into()))
        );
    }

    #[test]
    fn test_branches_and_jumps() {
        let branch = |condition: bool| {
            single_function(
                vec![
                    OpCode::PushConstant(0),
                    OpCode::BranchIfFalse(2),
                    OpCode::PushConstant(1),
                    OpCode::Jump(1),
                    OpCode::PushConstant(2),
                    OpCode::Return,
                ],
                vec![Value::Bool(condition), Value::Int(1), Value::Int(2)],
                0,
                1,
            )
        };
        assert_eq!(run(&branch(true)), Ok(Value::Int(1)));
        assert_eq!(run(&branch(false)), Ok(Value::Int(2)));
    }

    #[test]
    fn test_structs_and_enums_with_zero_one_and_many_values() {
        let empty: Program = single_function(vec![OpCode::MakeStruct(0), OpCode::Return], vec![], 0, 1);
        assert_eq!(run(&empty), Ok(Value::Struct(Vec::new().into())));
        let one: Program = single_function(
            vec![
                OpCode::PushConstant(0),
                OpCode::MakeEnum {
                    variant_index: VariantIndex::for_test(2),
                    payload_count: 1,
                },
                OpCode::Return,
            ],
            vec![Value::Int(5)],
            0,
            1,
        );
        assert_eq!(
            run(&one),
            Ok(Value::Enum {
                variant_index: VariantIndex::for_test(2),
                payload: vec![Value::Int(5)].into()
            })
        );
        let many: Program = single_function(
            vec![
                OpCode::PushConstant(0),
                OpCode::PushConstant(1),
                OpCode::MakeStruct(2),
                OpCode::GetField(1),
                OpCode::Return,
            ],
            vec![Value::Int(1), Value::Int(2)],
            0,
            2,
        );
        assert_eq!(run(&many), Ok(Value::Int(2)));
    }

    #[test]
    fn test_jump_unless_variant() {
        let matching = |variant_index: u16| {
            let variant_index: VariantIndex = VariantIndex::for_test(variant_index);
            single_function(
                vec![
                    OpCode::MakeEnum {
                        variant_index,
                        payload_count: 0,
                    },
                    OpCode::JumpUnlessVariant {
                        variant_index: VariantIndex::for_test(1),
                        offset: 2,
                    },
                    OpCode::PushConstant(0),
                    OpCode::Return,
                    OpCode::PushConstant(1),
                    OpCode::Return,
                ],
                vec![Value::Bool(true), Value::Bool(false)],
                0,
                1,
            )
        };
        assert_eq!(run(&matching(1)), Ok(Value::Bool(true)));
        assert_eq!(run(&matching(0)), Ok(Value::Bool(false)));
    }

    #[test]
    fn test_calls_pass_arguments_as_locals_and_restore_the_caller() {
        // function 0: main() = (double 21) ; function 1: double(x) = (+ x x)
        let instructions: Vec<OpCode> = vec![
            OpCode::PushConstant(0),
            OpCode::CallFunction(1),
            OpCode::Return,
            OpCode::GetLocal(0),
            OpCode::GetLocal(0),
            OpCode::CallBinary {
                operator: BinaryOperator::Add,
                operand: PrimitiveType::I64,
            },
            OpCode::Return,
        ];
        let functions: Vec<FunctionEntry> = vec![FunctionEntry::new(0, 0, 0), FunctionEntry::new(3, 1, 1)];
        let program: Program = Program::new(instructions, vec![Value::Int(21)], functions, 0, 3, 2);
        assert_eq!(run(&program), Ok(Value::Int(42)));
    }

    #[test]
    fn test_stacks_do_not_grow_while_running() {
        let instructions: Vec<OpCode> = vec![
            OpCode::PushConstant(0),
            OpCode::CallFunction(1),
            OpCode::Return,
            OpCode::GetLocal(0),
            OpCode::GetLocal(0),
            OpCode::CallBinary {
                operator: BinaryOperator::Add,
                operand: PrimitiveType::I64,
            },
            OpCode::Return,
        ];
        let functions: Vec<FunctionEntry> = vec![FunctionEntry::new(0, 0, 0), FunctionEntry::new(3, 1, 1)];
        let program: Program = Program::new(instructions, vec![Value::Int(1)], functions, 0, 3, 2);
        let mut vm: CarbideVm = CarbideVm::new();
        vm.reserve_for(&program);
        let (stack_capacity, call_capacity): (usize, usize) = (vm.stack_capacity(), vm.call_capacity());
        assert!(stack_capacity >= 3 && call_capacity >= 2);
        assert_eq!(vm.execute(&program), Ok(Value::Int(2)));
        assert_eq!(
            (vm.stack_capacity(), vm.call_capacity()),
            (stack_capacity, call_capacity)
        );
    }

    #[test]
    fn test_a_vm_runs_several_programs_after_an_error() {
        let failing: Program = single_function(
            vec![
                OpCode::PushConstant(0),
                OpCode::CallUnary {
                    operator: UnaryOperator::SquareRoot,
                    operand: PrimitiveType::F64,
                },
                OpCode::Return,
            ],
            vec![Value::Float(-1.0)],
            0,
            1,
        );
        let succeeding: Program =
            single_function(vec![OpCode::PushConstant(0), OpCode::Return], vec![Value::Unit], 3, 4);
        let mut vm: CarbideVm = CarbideVm::new();
        assert_eq!(vm.execute(&failing), Err(VmError::NegativeSquareRoot));
        assert_eq!(vm.execute(&succeeding), Ok(Value::Unit));
        assert_eq!(vm.execute(&succeeding), Ok(Value::Unit));
    }

    fn square_each_program() -> Program {
        loop_program(
            None,
            OpCode::MapFunction(1),
            vec![
                OpCode::GetLocal(0),
                OpCode::GetLocal(0),
                OpCode::CallBinary {
                    operator: BinaryOperator::Multiply,
                    operand: PrimitiveType::I64,
                },
                OpCode::Return,
            ],
            1,
        )
    }

    #[test]
    fn test_a_run_within_its_gas_limit_succeeds_and_reports_the_gas_it_used() {
        let program: Program =
            single_function(vec![OpCode::PushConstant(0), OpCode::Return], vec![Value::Int(7)], 0, 1);
        let mut vm: CarbideVm = CarbideVm::new();
        assert_eq!(vm.gas_used(), Gas::new(0));
        assert_eq!(vm.execute_with_gas(&program, Gas::new(2)), Ok(Value::Int(7)));
        assert_eq!(vm.gas_used(), Gas::new(2));
        assert_eq!(vm.execute_with_gas(&program, Gas::new(100)), Ok(Value::Int(7)));
        assert_eq!(vm.gas_used(), Gas::new(2));
        assert_eq!(vm.execute(&program), Ok(Value::Int(7)));
        assert_eq!(vm.gas_used(), Gas::new(2));
    }

    #[test]
    fn test_a_run_beyond_its_gas_limit_fails_and_the_vm_runs_again() {
        let program: Program =
            single_function(vec![OpCode::PushConstant(0), OpCode::Return], vec![Value::Int(7)], 0, 1);
        let mut vm: CarbideVm = CarbideVm::new();
        assert_eq!(vm.execute_with_gas(&program, Gas::new(1)), Err(VmError::GasExhausted));
        assert_eq!(vm.gas_used(), Gas::new(1));
        assert_eq!(vm.execute_with_gas(&program, Gas::new(0)), Err(VmError::GasExhausted));
        assert_eq!(vm.gas_used(), Gas::new(0));
        assert_eq!(vm.execute_with_gas(&program, Gas::new(2)), Ok(Value::Int(7)));
    }

    #[test]
    fn test_calls_and_elements_of_loops_spend_gas() {
        let program: Program = square_each_program();
        let mut vm: CarbideVm = CarbideVm::new();
        // Three instructions in the entry function, then for each of the two elements one step for the element and
        // four instructions in the function.
        assert_eq!(vm.execute_with_gas(&program, Gas::new(13)), Ok(ints(&[9, 16])));
        assert_eq!(vm.gas_used(), Gas::new(13));
        assert_eq!(vm.execute_with_gas(&program, Gas::new(12)), Err(VmError::GasExhausted));
    }

    #[test]
    fn test_each_element_of_a_fold_over_an_operator_spends_gas() {
        let program: Program = loop_program(
            Some(Value::Int(1)),
            OpCode::FoldOperator {
                operator: BinaryOperator::Add,
                operand: PrimitiveType::I64,
            },
            vec![],
            0,
        );
        let mut vm: CarbideVm = CarbideVm::new();
        // Four instructions and two elements.
        assert_eq!(vm.execute_with_gas(&program, Gas::new(6)), Ok(Value::Int(8)));
        assert_eq!(vm.execute_with_gas(&program, Gas::new(5)), Err(VmError::GasExhausted));
    }

    #[test]
    fn test_a_map_over_an_empty_list_spends_only_its_instructions() {
        let program: Program = Program::new(
            vec![
                OpCode::PushConstant(0),
                OpCode::MapOperator {
                    operator: UnaryOperator::SquareRoot,
                    operand: PrimitiveType::F64,
                },
                OpCode::Return,
            ],
            vec![Value::List(imbl::Vector::new())],
            vec![FunctionEntry::new(0, 0, 0)],
            0,
            1,
            1,
        );
        let mut vm: CarbideVm = CarbideVm::new();
        assert_eq!(
            vm.execute_with_gas(&program, Gas::new(3)),
            Ok(Value::List(imbl::Vector::new()))
        );
    }

    #[test]
    #[should_panic(expected = "proves unreachable")]
    fn test_unreachable_panics() {
        let _ = run(&single_function(vec![OpCode::Unreachable], vec![], 0, 0));
    }

    fn ints(numbers: &[i64]) -> Value {
        Value::List(numbers.iter().copied().map(Value::Int).collect())
    }

    #[test]
    fn test_make_list_with_zero_one_and_many_values() {
        for numbers in [vec![], vec![7], vec![1, 2, 3]] {
            let mut instructions: Vec<OpCode> = (0..numbers.len())
                .map(|index: usize| OpCode::PushConstant(u32::try_from(index).unwrap()))
                .collect();
            instructions.push(OpCode::CallCollection {
                operation: CollectionOperation::List,
                argument_count: u32::try_from(numbers.len()).unwrap(),
            });
            instructions.push(OpCode::Return);
            let constants: Vec<Value> = numbers.iter().copied().map(Value::Int).collect();
            let program: Program = single_function(instructions, constants, 0, numbers.len().max(1));
            assert_eq!(run(&program), Ok(ints(&numbers)));
        }
    }

    #[test]
    fn test_call_collection_pops_its_arguments() {
        let program: Program = single_function(
            vec![
                OpCode::PushConstant(0),
                OpCode::PushConstant(1),
                OpCode::CallCollection {
                    operation: CollectionOperation::Append,
                    argument_count: 2,
                },
                OpCode::Return,
            ],
            vec![ints(&[1]), Value::Int(2)],
            0,
            2,
        );
        assert_eq!(run(&program), Ok(ints(&[1, 2])));
    }

    /// A program whose entry function applies `instruction` to the list `[3, 4]` after pushing `initial`, if any, and
    /// whose second function is `callee`.
    fn loop_program(initial: Option<Value>, instruction: OpCode, callee: Vec<OpCode>, parameters: u32) -> Program {
        let mut constants: Vec<Value> = vec![ints(&[3, 4])];
        let mut instructions: Vec<OpCode> = Vec::new();
        if let Some(initial) = initial {
            constants.push(initial);
            instructions.push(OpCode::PushConstant(1));
        }
        instructions.extend([OpCode::PushConstant(0), instruction, OpCode::Return]);
        let callee_start: u32 = u32::try_from(instructions.len()).unwrap();
        instructions.extend(callee);
        let functions: Vec<FunctionEntry> = vec![
            FunctionEntry::new(0, 0, 0),
            FunctionEntry::new(callee_start, parameters, parameters),
        ];
        Program::new(instructions, constants, functions, 0, 4, 2)
    }

    #[test]
    fn test_map_function_calls_the_function_on_each_element() {
        let program: Program = loop_program(
            None,
            OpCode::MapFunction(1),
            vec![
                OpCode::GetLocal(0),
                OpCode::GetLocal(0),
                OpCode::CallBinary {
                    operator: BinaryOperator::Multiply,
                    operand: PrimitiveType::I64,
                },
                OpCode::Return,
            ],
            1,
        );
        assert_eq!(run(&program), Ok(ints(&[9, 16])));
    }

    #[test]
    fn test_fold_function_passes_the_accumulator_and_each_element() {
        let program: Program = loop_program(
            Some(Value::Int(1)),
            OpCode::FoldFunction(1),
            vec![
                OpCode::GetLocal(0),
                OpCode::GetLocal(1),
                OpCode::CallBinary {
                    operator: BinaryOperator::Subtract,
                    operand: PrimitiveType::I64,
                },
                OpCode::Return,
            ],
            2,
        );
        // ((1 - 3) - 4)
        assert_eq!(run(&program), Ok(Value::Int(-6)));
    }

    #[test]
    fn test_operators_over_lists() {
        let negate: Program = single_function(
            vec![
                OpCode::PushConstant(0),
                OpCode::MapOperator {
                    operator: UnaryOperator::Not,
                    operand: PrimitiveType::Bool,
                },
                OpCode::Return,
            ],
            vec![Value::List(
                vec![Value::Bool(true), Value::Bool(false)].into_iter().collect(),
            )],
            0,
            1,
        );
        assert_eq!(
            run(&negate),
            Ok(Value::List(
                vec![Value::Bool(false), Value::Bool(true)].into_iter().collect()
            ))
        );
        let sum: Program = loop_program(
            Some(Value::Int(10)),
            OpCode::FoldOperator {
                operator: BinaryOperator::Add,
                operand: PrimitiveType::I64,
            },
            Vec::new(),
            0,
        );
        assert_eq!(run(&sum), Ok(Value::Int(17)));
    }

    #[test]
    fn test_fold_over_sets_and_maps() {
        let set: Value = Value::Set(
            [5, 6]
                .into_iter()
                .map(|number: i64| OrderedValue::new(Value::Int(number)))
                .collect(),
        );
        let program: Program = single_function(
            vec![
                OpCode::PushConstant(0),
                OpCode::PushConstant(1),
                OpCode::FoldOperator {
                    operator: BinaryOperator::Add,
                    operand: PrimitiveType::I64,
                },
                OpCode::Return,
            ],
            vec![Value::Int(1), set],
            0,
            2,
        );
        assert_eq!(run(&program), Ok(Value::Int(12)));
        // A function of three parameters adds a map's keys and values to the accumulator.
        let entries: Value = Value::Map(
            [(1, 10), (2, 20)]
                .into_iter()
                .map(|(key, value): (i64, i64)| (OrderedValue::new(Value::Int(key)), Value::Int(value)))
                .collect(),
        );
        let add: [OpCode; 6] = [
            OpCode::GetLocal(0),
            OpCode::GetLocal(1),
            OpCode::GetLocal(2),
            OpCode::CallBinary {
                operator: BinaryOperator::Add,
                operand: PrimitiveType::I64,
            },
            OpCode::CallBinary {
                operator: BinaryOperator::Add,
                operand: PrimitiveType::I64,
            },
            OpCode::Return,
        ];
        let mut instructions: Vec<OpCode> = vec![
            OpCode::PushConstant(0),
            OpCode::PushConstant(1),
            OpCode::FoldFunction(1),
            OpCode::Return,
        ];
        instructions.extend(add);
        let functions: Vec<FunctionEntry> = vec![FunctionEntry::new(0, 0, 0), FunctionEntry::new(4, 3, 3)];
        let program: Program = Program::new(instructions, vec![Value::Int(100), entries], functions, 0, 5, 2);
        assert_eq!(run(&program), Ok(Value::Int(133)));
    }

    #[test]
    fn test_an_error_inside_a_loop_stops_the_program_and_the_vm_runs_again() {
        let divide: Vec<OpCode> = vec![
            OpCode::PushConstant(1),
            OpCode::GetLocal(0),
            OpCode::CallBinary {
                operator: BinaryOperator::Divide,
                operand: PrimitiveType::I64,
            },
            OpCode::Return,
        ];
        let mut failing: Program = loop_program(None, OpCode::MapFunction(1), divide, 1);
        failing = Program::new(
            failing.instructions().to_vec(),
            vec![ints(&[1, 0]), Value::Int(5)],
            failing.functions().to_vec(),
            0,
            4,
            2,
        );
        let mut vm: CarbideVm = CarbideVm::new();
        assert_eq!(vm.execute(&failing), Err(VmError::DivideByZero));
        let succeeding: Program =
            single_function(vec![OpCode::PushConstant(0), OpCode::Return], vec![Value::Int(1)], 0, 1);
        assert_eq!(vm.execute(&succeeding), Ok(Value::Int(1)));
    }

    #[test]
    #[should_panic(expected = "`map` expects a list")]
    fn test_map_of_something_that_is_not_a_list_panics() {
        let program: Program = single_function(
            vec![OpCode::PushConstant(0), OpCode::MapFunction(0), OpCode::Return],
            vec![Value::Unit],
            0,
            1,
        );
        let _ = run(&program);
    }

    #[test]
    #[should_panic(expected = "`fold` expects a list, set, or map")]
    fn test_fold_of_something_that_is_not_a_collection_panics() {
        let program: Program = single_function(
            vec![
                OpCode::PushConstant(0),
                OpCode::PushConstant(0),
                OpCode::FoldOperator {
                    operator: BinaryOperator::Add,
                    operand: PrimitiveType::I64,
                },
                OpCode::Return,
            ],
            vec![Value::Unit],
            0,
            2,
        );
        let _ = run(&program);
    }

    mod host_calls {
        use crate::error::VmError;
        use crate::host::{BoundProgram, HostError, HostRegistry};
        use crate::host_type::HostType;
        use crate::opcode::OpCode;
        use crate::ordered_value::OrderedValue;
        use crate::program::{FunctionEntry, HostFunctionEntry, HostSignature, Program};
        use crate::value::Value;
        use crate::value_kind::ValueKind;
        use crate::vm::CarbideVm;
        use carbide_ast::BinaryOperator;
        use carbide_types::PrimitiveType;
        use smol_str::SmolStr;

        fn one(_: &(), _: &[Value]) -> Result<Value, HostError> {
            Ok(Value::Int(1))
        }

        /// The signature of a host function that takes `parameter_count` integers and returns `return_type`.
        fn signature(parameter_count: usize, return_type: HostType) -> HostSignature {
            HostSignature::new(vec![HostType::Int64; parameter_count], return_type)
        }

        /// The integers among `arguments`; anything else is a failure of the host function.
        fn integers(arguments: &[Value]) -> Result<Vec<i64>, HostError> {
            arguments
                .iter()
                .map(|argument: &Value| match argument {
                    Value::Int(value) => Ok(*value),
                    _ => Err(HostError::new("expected integers")),
                })
                .collect()
        }

        #[test]
        fn test_integers() {
            assert_eq!(integers(&[]), Ok(Vec::new()));
            assert_eq!(integers(&[Value::Int(1), Value::Int(2)]), Ok(vec![1, 2]));
            assert_eq!(
                integers(&[Value::Int(1), Value::Unit]),
                Err(HostError::new("expected integers"))
            );
        }

        /// `main` pushes `constants`, calls host function 0 with that many arguments, and returns its result, which
        /// is of the kind `return_type`.
        fn calling_host(constants: Vec<Value>, name: &str, return_type: HostType) -> Program {
            let argument_count: u32 = u32::try_from(constants.len()).unwrap();
            let mut instructions: Vec<OpCode> = (0..argument_count).map(OpCode::PushConstant).collect();
            instructions.extend([OpCode::CallHost(0), OpCode::Return]);
            Program::new(
                instructions,
                constants,
                vec![FunctionEntry::new(0, 0, 0)],
                0,
                argument_count as usize + 1,
                1,
            )
            .with_host_functions(vec![HostFunctionEntry::new(
                SmolStr::new(name),
                signature(argument_count as usize, return_type),
            )])
        }

        fn run<Context>(
            program: &Program,
            registry: &HostRegistry<Context>,
            context: &Context,
        ) -> Result<Value, VmError> {
            let bound: BoundProgram<'_, Context> = registry.bind(program).unwrap();
            CarbideVm::new().execute_with_context(&bound, context)
        }

        #[test]
        fn test_zero_argument_host_function_reads_the_context() {
            let mut registry: HostRegistry<f64> = HostRegistry::new();
            registry
                .register(
                    "gravity",
                    signature(0, HostType::Float64),
                    |context: &f64, _: &[Value]| Ok(Value::Float(*context)),
                )
                .unwrap();
            let program: Program = calling_host(Vec::new(), "gravity", HostType::Float64);
            assert_eq!(run(&program, &registry, &9.5), Ok(Value::Float(9.5)));
            assert_eq!(run(&program, &registry, &1.5), Ok(Value::Float(1.5)));
        }

        #[test]
        fn test_single_argument_host_function() {
            let mut registry: HostRegistry<()> = HostRegistry::new();
            registry
                .register(
                    "negate",
                    signature(1, HostType::Int64),
                    |_: &(), arguments: &[Value]| Ok(Value::Int(-integers(arguments).unwrap()[0])),
                )
                .unwrap();
            let program: Program = calling_host(vec![Value::Int(5)], "negate", HostType::Int64);
            assert_eq!(run(&program, &registry, &()), Ok(Value::Int(-5)));
        }

        #[test]
        fn test_multi_argument_host_function_gets_its_arguments_in_order() {
            let mut registry: HostRegistry<()> = HostRegistry::new();
            registry
                .register(
                    "subtract",
                    signature(3, HostType::Int64),
                    |_: &(), arguments: &[Value]| {
                        let integers: Vec<i64> = integers(arguments).unwrap();
                        Ok(Value::Int(integers[0] - integers[1] - integers[2]))
                    },
                )
                .unwrap();
            let program: Program = calling_host(
                vec![Value::Int(10), Value::Int(3), Value::Int(1)],
                "subtract",
                HostType::Int64,
            );
            assert_eq!(run(&program, &registry, &()), Ok(Value::Int(6)));
        }

        #[test]
        fn test_arguments_are_removed_from_the_stack_below_other_values() {
            // main() = (+ 100 (add-one 1))
            let mut registry: HostRegistry<()> = HostRegistry::new();
            registry
                .register(
                    "add-one",
                    signature(1, HostType::Int64),
                    |_: &(), arguments: &[Value]| Ok(Value::Int(integers(arguments).unwrap()[0] + 1)),
                )
                .unwrap();
            let instructions: Vec<OpCode> = vec![
                OpCode::PushConstant(0),
                OpCode::PushConstant(1),
                OpCode::CallHost(0),
                OpCode::CallBinary {
                    operator: BinaryOperator::Add,
                    operand: PrimitiveType::I64,
                },
                OpCode::Return,
            ];
            let program: Program = Program::new(
                instructions,
                vec![Value::Int(100), Value::Int(1)],
                vec![FunctionEntry::new(0, 0, 0)],
                0,
                3,
                1,
            )
            .with_host_functions(vec![HostFunctionEntry::new(
                SmolStr::new("add-one"),
                signature(1, HostType::Int64),
            )]);
            assert_eq!(run(&program, &registry, &()), Ok(Value::Int(102)));
        }

        #[test]
        fn test_host_failure_ends_the_run() {
            let mut registry: HostRegistry<()> = HostRegistry::new();
            registry
                .register("fail", signature(0, HostType::Int64), |_: &(), _: &[Value]| {
                    Err(HostError::new("no path"))
                })
                .unwrap();
            assert_eq!(
                run(&calling_host(Vec::new(), "fail", HostType::Int64), &registry, &()),
                Err(VmError::HostFailure {
                    function: SmolStr::new("fail"),
                    message: SmolStr::new("no path"),
                })
            );
        }

        #[test]
        fn test_a_result_of_the_wrong_kind_ends_the_run() {
            let mut registry: HostRegistry<()> = HostRegistry::new();
            registry.register("one", signature(0, HostType::Float64), one).unwrap();
            assert_eq!(
                run(&calling_host(Vec::new(), "one", HostType::Float64), &registry, &()),
                Err(VmError::HostResultMismatch {
                    function: SmolStr::new("one"),
                    expected: HostType::Float64,
                    found: ValueKind::Int,
                })
            );
        }

        #[test]
        fn test_host_panic_ends_the_run_and_the_vm_runs_again() {
            let mut registry: HostRegistry<()> = HostRegistry::new();
            registry
                .register("explode", signature(1, HostType::Int64), |_: &(), _: &[Value]| {
                    panic!("boom")
                })
                .unwrap();
            registry.register("calm", signature(0, HostType::Int64), one).unwrap();
            let exploding: Program = calling_host(vec![Value::Int(1)], "explode", HostType::Int64);
            let calm: Program = calling_host(Vec::new(), "calm", HostType::Int64);
            let exploding_bound: BoundProgram<'_, ()> = registry.bind(&exploding).unwrap();
            let calm_bound: BoundProgram<'_, ()> = registry.bind(&calm).unwrap();
            let mut vm: CarbideVm = CarbideVm::new();
            assert_eq!(
                vm.execute_with_context(&exploding_bound, &()),
                Err(VmError::HostPanic {
                    function: SmolStr::new("explode"),
                    message: SmolStr::new("boom"),
                })
            );
            assert_eq!(vm.execute_with_context(&calm_bound, &()), Ok(Value::Int(1)));
        }

        #[test]
        fn test_host_function_called_from_a_nested_call() {
            // main() = (map twice [1, 2]) ; twice(x) = (double x), with `double` on the host.
            let mut registry: HostRegistry<()> = HostRegistry::new();
            registry
                .register(
                    "double",
                    signature(1, HostType::Int64),
                    |_: &(), arguments: &[Value]| Ok(Value::Int(integers(arguments).unwrap()[0] * 2)),
                )
                .unwrap();
            let instructions: Vec<OpCode> = vec![
                OpCode::PushConstant(0),
                OpCode::MapFunction(1),
                OpCode::Return,
                OpCode::GetLocal(0),
                OpCode::CallHost(0),
                OpCode::Return,
            ];
            let list: Value = Value::List([Value::Int(1), Value::Int(2)].into_iter().collect());
            let functions: Vec<FunctionEntry> = vec![FunctionEntry::new(0, 0, 0), FunctionEntry::new(3, 1, 1)];
            let program: Program =
                Program::new(instructions, vec![list], functions, 0, 4, 2).with_host_functions(vec![
                    HostFunctionEntry::new(SmolStr::new("double"), signature(1, HostType::Int64)),
                ]);
            let expected: Value = Value::List([Value::Int(2), Value::Int(4)].into_iter().collect());
            assert_eq!(run(&program, &registry, &()), Ok(expected));
        }

        #[test]
        fn test_execute_without_a_registry_reports_the_missing_function() {
            assert_eq!(
                CarbideVm::new().execute(&calling_host(Vec::new(), "missing", HostType::Int64)),
                Err(VmError::UnboundHostFunction(SmolStr::new("missing")))
            );
        }

        fn list(values: &[i64]) -> Value {
            Value::List(values.iter().map(|value: &i64| Value::Int(*value)).collect())
        }

        fn sum_host(parameter_count: usize) -> HostRegistry<()> {
            let mut registry: HostRegistry<()> = HostRegistry::new();
            registry
                .register(
                    "sum",
                    signature(parameter_count, HostType::Int64),
                    |_: &(), arguments: &[Value]| Ok(Value::Int(integers(arguments).unwrap().iter().sum())),
                )
                .unwrap();
            registry
        }

        /// `main` pushes the constants and runs `instruction`, which calls host function 0, on them.
        fn looping(instruction: OpCode, constants: Vec<Value>, host_parameter_count: usize) -> Program {
            let mut instructions: Vec<OpCode> = (0..u32::try_from(constants.len()).unwrap())
                .map(OpCode::PushConstant)
                .collect();
            instructions.extend([instruction, OpCode::Return]);
            Program::new(instructions, constants, vec![FunctionEntry::new(0, 0, 0)], 0, 3, 1).with_host_functions(vec![
                HostFunctionEntry::new(SmolStr::new("sum"), signature(host_parameter_count, HostType::Int64)),
            ])
        }

        #[test]
        fn test_map_with_a_host_function_over_zero_one_and_many_elements() {
            let registry: HostRegistry<()> = sum_host(1);
            for (elements, expected) in [(vec![], vec![]), (vec![4], vec![4]), (vec![1, 2, 3], vec![1, 2, 3])] {
                let program: Program = looping(OpCode::MapHost(0), vec![list(&elements)], 1);
                assert_eq!(run(&program, &registry, &()), Ok(list(&expected)));
            }
        }

        #[test]
        fn test_fold_with_a_host_function_over_a_list_and_a_set() {
            let registry: HostRegistry<()> = sum_host(2);
            let program: Program = looping(OpCode::FoldHost(0), vec![Value::Int(10), list(&[1, 2, 3])], 2);
            assert_eq!(run(&program, &registry, &()), Ok(Value::Int(16)));
            let empty: Program = looping(OpCode::FoldHost(0), vec![Value::Int(10), list(&[])], 2);
            assert_eq!(run(&empty, &registry, &()), Ok(Value::Int(10)));
            let set: Value = Value::Set([OrderedValue::new(Value::Int(5))].into_iter().collect());
            let program: Program = looping(OpCode::FoldHost(0), vec![Value::Int(10), set], 2);
            assert_eq!(run(&program, &registry, &()), Ok(Value::Int(15)));
        }

        #[test]
        fn test_fold_with_a_host_function_over_a_map_passes_the_key_and_the_value() {
            let registry: HostRegistry<()> = sum_host(3);
            let map: Value = Value::Map(
                [
                    (OrderedValue::new(Value::Int(1)), Value::Int(20)),
                    (OrderedValue::new(Value::Int(2)), Value::Int(30)),
                ]
                .into_iter()
                .collect(),
            );
            let program: Program = looping(OpCode::FoldHost(0), vec![Value::Int(100), map], 3);
            assert_eq!(run(&program, &registry, &()), Ok(Value::Int(153)));
        }

        #[test]
        fn test_a_host_failure_inside_map_and_fold_ends_the_run() {
            let mut registry: HostRegistry<()> = HostRegistry::new();
            registry
                .register("sum", signature(1, HostType::Int64), |_: &(), _: &[Value]| {
                    Err(HostError::new("nope"))
                })
                .unwrap();
            let failure: VmError = VmError::HostFailure {
                function: SmolStr::new("sum"),
                message: SmolStr::new("nope"),
            };
            let mapping: Program = looping(OpCode::MapHost(0), vec![list(&[1])], 1);
            assert_eq!(run(&mapping, &registry, &()), Err(failure.clone()));
            let mut folding_registry: HostRegistry<()> = HostRegistry::new();
            folding_registry
                .register("sum", signature(2, HostType::Int64), |_: &(), _: &[Value]| {
                    Err(HostError::new("nope"))
                })
                .unwrap();
            let folding: Program = looping(OpCode::FoldHost(0), vec![Value::Int(0), list(&[1])], 2);
            assert_eq!(run(&folding, &folding_registry, &()), Err(failure));
        }
    }
}

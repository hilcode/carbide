use crate::arithmetic::Arithmetic;
use crate::error::VmError;
use crate::opcode::OpCode;
use crate::program::{FunctionEntry, Program};
use crate::value::Value;
use carbide_ast::Builtin;
use carbide_types::PrimitiveType;
use std::sync::Arc;

/// One active function call.
#[derive(Debug, Clone, Copy)]
struct CallFrame {
    /// Where to continue in the caller once this call returns.
    return_address: usize,
    /// The position on the operand stack of the first local of the call.
    locals_base: usize,
}

/// Runs programs.
///
/// The operand stack holds the locals of every active call, each call's locals directly below its temporaries.
/// Both stacks are allocated to the sizes that the program declares before it starts and never grow while it runs.
/// A VM can run any number of programs one after the other, reusing its allocations.
#[derive(Debug, Default)]
pub struct CarbideVm {
    stack: Vec<Value>,
    frames: Vec<CallFrame>,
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

    /// Calls the entry function of `program`, which takes no arguments, and returns its result.
    pub fn execute(&mut self, program: &Program) -> Result<Value, VmError> {
        self.stack.clear();
        self.frames.clear();
        self.reserve_for(program);
        let mut instruction_pointer: usize = self.enter(program.entry_function(), 0);
        loop {
            let instruction: OpCode = program.instructions()[instruction_pointer];
            instruction_pointer += 1;
            if let Some(result) = self.step(program, instruction, &mut instruction_pointer)? {
                return Ok(result);
            }
        }
    }

    /// Executes one instruction. Returns the result of the program once its entry function returns.
    fn step(
        &mut self,
        program: &Program,
        instruction: OpCode,
        instruction_pointer: &mut usize,
    ) -> Result<Option<Value>, VmError> {
        match instruction {
            OpCode::PushConstant(index) => self.stack.push(program.constants()[index as usize].clone()),
            OpCode::GetLocal(slot) => self.get_local(slot),
            OpCode::SetLocal(slot) => self.set_local(slot),
            OpCode::CallFunction(index) => {
                let callee: &FunctionEntry = &program.functions()[index as usize];
                *instruction_pointer = self.enter(callee, *instruction_pointer);
            }
            OpCode::CallBuiltin { builtin, operand } => self.call_builtin(builtin, operand)?,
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
            OpCode::Return => return Ok(self.leave(instruction_pointer)),
            OpCode::Unreachable => panic!("reached code that the checker proves unreachable"),
        }
        Ok(None)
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
    /// was the last one.
    fn leave(&mut self, instruction_pointer: &mut usize) -> Option<Value> {
        let result: Value = self.pop();
        let frame: CallFrame = self.frames.pop().expect("a returning function has a call frame");
        self.stack.truncate(frame.locals_base);
        if self.frames.is_empty() {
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

    fn call_builtin(&mut self, builtin: Builtin, operand: PrimitiveType) -> Result<(), VmError> {
        let result: Value = match builtin {
            Builtin::Not | Builtin::SquareRoot => {
                let argument: Value = self.pop();
                Arithmetic::apply_unary(builtin, operand, &argument)?
            }
            _ => {
                let right: Value = self.pop();
                let left: Value = self.pop();
                Arithmetic::apply_binary(builtin, operand, &left, &right)?
            }
        };
        self.stack.push(result);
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
    use crate::opcode::OpCode;
    use crate::program::{FunctionEntry, Program};
    use crate::value::Value;
    use carbide_ast::Builtin;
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
    fn test_builtin_calls_with_one_and_two_arguments() {
        let negate: Program = single_function(
            vec![
                OpCode::PushConstant(0),
                OpCode::CallBuiltin {
                    builtin: Builtin::Not,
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
                OpCode::CallBuiltin {
                    builtin: Builtin::Subtract,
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
                OpCode::CallBuiltin {
                    builtin: Builtin::Divide,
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
            OpCode::CallBuiltin {
                builtin: Builtin::Add,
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
            OpCode::CallBuiltin {
                builtin: Builtin::Add,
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
                OpCode::CallBuiltin {
                    builtin: Builtin::SquareRoot,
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

    #[test]
    #[should_panic(expected = "proves unreachable")]
    fn test_unreachable_panics() {
        let _ = run(&single_function(vec![OpCode::Unreachable], vec![], 0, 0));
    }
}

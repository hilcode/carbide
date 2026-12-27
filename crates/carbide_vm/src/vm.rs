use crate::address::{FrameBase, InstructionAddress};
use crate::builtin::BuiltinCall;
use crate::call_stack::{CallFrame, CallStack};
use crate::error::ExecutionError;
use crate::opcode::OpCode;
use crate::program::{FunctionEntry, Program};
use crate::stack::OperandStack;
use crate::value::{SharedValueList, Value};

/// Runs programs.
///
/// Both stacks are allocated to the limits of a program before it starts, and never grow while it runs. A VM can run
/// any number of programs one after the other, reusing its allocations.
#[derive(Debug, Default)]
pub struct CarbideVm {
    stack: OperandStack,
    frames: CallStack,
}

impl CarbideVm {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Calls the entry function of `program` and returns its result.
    ///
    /// # Errors
    ///
    /// If an arithmetic operation fails. The VM then lets go of the values of the run.
    ///
    /// # Panics
    ///
    /// If the program breaks an invariant of the VM, which a compiled program never does.
    pub fn execute(&mut self, program: &Program) -> Result<Value, ExecutionError> {
        self.prepare(program);
        // Where the locals of the running function are, kept at hand because many instructions need it.
        let (mut instruction_pointer, mut locals_base): (InstructionAddress, FrameBase) =
            self.enter(program.entry_function(), InstructionAddress::START);
        loop {
            let address: InstructionAddress = instruction_pointer;
            let instruction: OpCode = program.instruction(address);
            instruction_pointer = instruction_pointer.next();
            match instruction {
                OpCode::PushConstant(index) => self.stack.push(program.constant(index).clone()),
                OpCode::GetLocal(slot) => {
                    let value: Value = self.stack.local(locals_base, slot).clone();
                    self.stack.push(value);
                }
                OpCode::SetLocal(slot) => {
                    let value: Value = self.stack.pop();
                    self.stack.set_local(locals_base, slot, value);
                }
                OpCode::TeeLocal(slot) => {
                    let value: Value = self.stack.top().clone();
                    self.stack.set_local(locals_base, slot, value);
                }
                OpCode::CallFunction(call) => {
                    (instruction_pointer, locals_base) =
                        self.enter(program.function(call.callee()), instruction_pointer);
                }
                OpCode::CallBuiltin(builtin) => {
                    if let Err(error) = BuiltinCall::apply(builtin.operation(), &mut self.stack) {
                        self.discard();
                        return Err(program.failure(error, address));
                    }
                }
                OpCode::BranchIfFalse(offset) => {
                    if !self.stack.pop().expect_bool() {
                        instruction_pointer = instruction_pointer.offset_by(offset);
                    }
                }
                OpCode::Jump(offset) => instruction_pointer = instruction_pointer.offset_by(offset),
                OpCode::JumpUnlessVariant { variant_index, offset } => {
                    if self.stack.pop().variant_index() != variant_index {
                        instruction_pointer = instruction_pointer.offset_by(offset);
                    }
                }
                OpCode::MakeStruct(field_count) => {
                    let fields: SharedValueList = self.stack.pop_parts(field_count);
                    self.stack.push(Value::Struct(fields));
                }
                OpCode::MakeEnum {
                    variant_index,
                    payload_count,
                } => {
                    let payload: SharedValueList = self.stack.pop_parts(payload_count);
                    self.stack.push(Value::Enum { variant_index, payload });
                }
                OpCode::GetField(part_index) => {
                    let instance: Value = self.stack.pop();
                    let part: &Value = part_index.select(instance.parts()).expect("the value has this part");
                    self.stack.push(part.clone());
                }
                OpCode::Return => {
                    let result: Value = self.stack.pop();
                    let frame: CallFrame = self.frames.pop();
                    self.stack.close_frame(frame.locals_base());
                    let Some(caller): Option<CallFrame> = self.frames.top() else {
                        return Ok(result);
                    };
                    locals_base = caller.locals_base();
                    self.stack.push(result);
                    instruction_pointer = frame.return_address();
                }
                OpCode::Unreachable => panic!("reached code that the checker proves unreachable"),
            }
        }
    }

    /// Empties both stacks, and keeps their allocations.
    fn discard(&mut self) {
        self.stack.clear();
        self.frames.clear();
    }

    /// Discards what an earlier run left, and makes room for the stacks of `program`.
    fn prepare(&mut self, program: &Program) {
        self.discard();
        self.stack.prepare(program.stack_limit());
        self.frames.prepare(program.stack_limit());
    }

    /// Starts a call whose arguments are on top of the stack, and gives the address of its first instruction and where
    /// its locals are.
    fn enter(&mut self, callee: &FunctionEntry, return_address: InstructionAddress) -> (InstructionAddress, FrameBase) {
        let locals_base: FrameBase = self.stack.open_frame(callee.layout());
        self.frames.push(CallFrame::new(return_address, locals_base));
        (callee.start(), locals_base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::{ConstantIndex, FunctionIndex, LocalSlot};
    use crate::error::VmError;
    use crate::operation::BuiltinOperation;
    use crate::program::{FrameLayout, JumpKind, OpenFunction, OpenJump, ProgramBuilder, StackLimit};
    use carbide_tree::NodePosition;
    use carbide_types::{Arity, Builtin, FunctionName, NodeLocation, PartIndex, PrimitiveType, VariantIndex};

    impl Program {
        fn name(text: &str) -> FunctionName {
            FunctionName::new(text).unwrap()
        }

        /// `main() = double(21)` and `double(x) = x + x`.
        fn doubling() -> Program {
            Program::doubling_within(StackLimit::new(3, 2))
        }

        /// `doubling`, run with stacks of `limit`.
        fn doubling_within(limit: StackLimit) -> Program {
            let mut builder: ProgramBuilder = ProgramBuilder::new();
            let double: FunctionIndex =
                builder.build_function(Program::name("double"), |mut function: OpenFunction<'_, '_>| {
                    function.emit(OpCode::GetLocal(LocalSlot::FIRST));
                    function.emit(OpCode::GetLocal(LocalSlot::FIRST));
                    let add: BuiltinOperation = BuiltinOperation::of(Builtin::Add, PrimitiveType::I64).unwrap();
                    function.emit_builtin(add, NodePosition::at(2));
                    function.emit(OpCode::Return);
                    function.end(FrameLayout::of_parameters(Arity::ONE), StackLimit::new(3, 1))
                });
            let main: FunctionIndex =
                builder.build_function(Program::name("main"), |mut function: OpenFunction<'_, '_>| {
                    let constant: ConstantIndex = function.add_constant(Value::Int(21));
                    function.emit(OpCode::PushConstant(constant));
                    function.emit_call(double);
                    function.emit(OpCode::Return);
                    function.end(FrameLayout::of_parameters(Arity::NONE), limit)
                });
            builder.finish(main)
        }

        /// Builds a variant that holds `payload`, and gives that value back if it is the second variant.
        fn matching(variant_index: VariantIndex, payload: &[Value]) -> Program {
            let mut builder: ProgramBuilder = ProgramBuilder::new();
            let main: FunctionIndex =
                builder.build_function(Program::name("main"), |mut function: OpenFunction<'_, '_>| {
                    for value in payload {
                        let constant: ConstantIndex = function.add_constant(value.clone());
                        function.emit(OpCode::PushConstant(constant));
                    }
                    function.emit(OpCode::MakeEnum {
                        variant_index,
                        payload_count: Arity::of(payload.len()),
                    });
                    function.emit(OpCode::TeeLocal(LocalSlot::FIRST));
                    let failure: OpenJump<'_> = function.emit_jump(JumpKind::UnlessVariant(VariantIndex::at(1)));
                    function.emit(OpCode::GetLocal(LocalSlot::FIRST));
                    function.emit(OpCode::Return);
                    function.land_here(failure);
                    let constant: ConstantIndex = function.add_constant(Value::Void);
                    function.emit(OpCode::PushConstant(constant));
                    function.emit(OpCode::Return);
                    function.end(
                        FrameLayout::of_parameters(Arity::NONE).with_locals_before(LocalSlot::FIRST.next()),
                        StackLimit::new(3, 1),
                    )
                });
            builder.finish(main)
        }
    }

    #[test]
    fn test_calls_pass_arguments_as_locals_and_return_to_the_caller() {
        assert_eq!(CarbideVm::new().execute(&Program::doubling()), Ok(Value::Int(42)));
    }

    #[test]
    fn test_enum_values_are_built_and_tested_for_their_variant() {
        let mut vm: CarbideVm = CarbideVm::new();
        for payload in [vec![], vec![Value::Int(1)], vec![Value::Int(1), Value::Bool(true)]] {
            let expected: Value = Value::Enum {
                variant_index: VariantIndex::at(1),
                payload: payload.iter().cloned().collect(),
            };
            assert_eq!(
                vm.execute(&Program::matching(VariantIndex::at(1), &payload)),
                Ok(expected)
            );
        }
        assert_eq!(
            vm.execute(&Program::matching(VariantIndex::at(0), &[])),
            Ok(Value::Void)
        );
    }

    #[test]
    fn test_parts_of_a_struct_are_taken_and_branches_are_followed() {
        for (condition, expected) in [(true, 10), (false, 20)] {
            let mut builder: ProgramBuilder = ProgramBuilder::new();
            let main: FunctionIndex =
                builder.build_function(Program::name("main"), |mut function: OpenFunction<'_, '_>| {
                    let constants: [ConstantIndex; 3] = [Value::Int(10), Value::Int(20), Value::Bool(condition)]
                        .map(|value: Value| function.add_constant(value));
                    function.emit(OpCode::PushConstant(constants[0]));
                    function.emit(OpCode::PushConstant(constants[1]));
                    function.emit(OpCode::MakeStruct(Arity::TWO));
                    function.emit(OpCode::SetLocal(LocalSlot::FIRST));
                    function.emit(OpCode::PushConstant(constants[2]));
                    let otherwise: OpenJump<'_> = function.emit_jump(JumpKind::IfFalse);
                    let parts: Vec<PartIndex> = PartIndex::all().take(2).collect();
                    function.emit(OpCode::GetLocal(LocalSlot::FIRST));
                    function.emit(OpCode::GetField(parts[0]));
                    let end: OpenJump<'_> = function.emit_jump(JumpKind::Always);
                    function.land_here(otherwise);
                    function.emit(OpCode::GetLocal(LocalSlot::FIRST));
                    function.emit(OpCode::GetField(parts[1]));
                    function.land_here(end);
                    function.emit(OpCode::Return);
                    function.end(
                        FrameLayout::of_parameters(Arity::NONE).with_locals_before(LocalSlot::FIRST.next()),
                        StackLimit::new(3, 1),
                    )
                });
            let program: Program = builder.finish(main);
            assert_eq!(CarbideVm::new().execute(&program), Ok(Value::Int(expected)));
        }
    }

    #[test]
    fn test_stacks_are_allocated_before_running_and_do_not_grow() {
        let program: Program = Program::doubling();
        let mut vm: CarbideVm = CarbideVm::new();
        vm.prepare(&program);
        let capacities: (usize, usize) = (vm.stack.capacity(), vm.frames.capacity());
        assert!(capacities.0 >= 3 && capacities.1 >= 2);
        for _ in 0..2 {
            assert_eq!(vm.execute(&program), Ok(Value::Int(42)));
            assert_eq!((vm.stack.capacity(), vm.frames.capacity()), capacities);
        }
    }

    #[test]
    fn test_a_vm_runs_another_program_after_an_error() {
        let mut builder: ProgramBuilder = ProgramBuilder::new();
        let main: FunctionIndex =
            builder.build_function(Program::name("main"), |mut function: OpenFunction<'_, '_>| {
                // The first value is still on the stack when the square root of the second fails.
                for number in [1.0, -1.0] {
                    let constant: ConstantIndex = function.add_constant(Value::Float(number));
                    function.emit(OpCode::PushConstant(constant));
                }
                let square_root: BuiltinOperation =
                    BuiltinOperation::of(Builtin::SquareRoot, PrimitiveType::F64).unwrap();
                function.emit_builtin(square_root, NodePosition::at(2));
                function.end(FrameLayout::of_parameters(Arity::NONE), StackLimit::new(2, 1))
            });
        let failing: Program = builder.finish(main);
        let mut vm: CarbideVm = CarbideVm::new();
        let failure: ExecutionError = vm.execute(&failing).unwrap_err();
        assert_eq!(failure.kind(), VmError::NegativeSquareRoot);
        assert_eq!(
            failure.location(),
            &NodeLocation::new(Program::name("main"), NodePosition::at(2))
        );
        assert_eq!(
            failure.to_string(),
            "Square root of a negative number in function `main`"
        );
        assert!(vm.stack.is_empty() && vm.frames.is_empty());
        assert_eq!(vm.execute(&Program::doubling()), Ok(Value::Int(42)));
    }

    #[test]
    #[cfg(debug_assertions)]
    #[should_panic(expected = "the call stack exceeds its limit")]
    fn test_calling_beyond_the_limit_panics_in_debug_builds() {
        CarbideVm::new()
            .execute(&Program::doubling_within(StackLimit::new(3, 1)))
            .unwrap();
    }

    #[test]
    #[should_panic(expected = "proves unreachable")]
    fn test_unreachable_code_panics() {
        let mut builder: ProgramBuilder = ProgramBuilder::new();
        let main: FunctionIndex =
            builder.build_function(Program::name("main"), |mut function: OpenFunction<'_, '_>| {
                function.emit(OpCode::Unreachable);
                function.end(FrameLayout::of_parameters(Arity::NONE), StackLimit::new(0, 1))
            });
        CarbideVm::new().execute(&builder.finish(main)).unwrap();
    }
}

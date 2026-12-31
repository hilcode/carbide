use carbide_tree::NodePosition;
use carbide_types::CollectionFunction;
use carbide_types::{Arity, PartIndex, VariantIndex};
use carbide_vm::{
    BuiltinOperation, CallRequirement, ConstantIndex, EndedFunction, FrameLayout, FunctionIndex, JumpKind, LocalSlot,
    LoopStart, OpCode, OpenFunction, OpenJump, StackLimit, Value,
};

/// What an instruction pushes once it has popped its operands.
#[derive(Debug, Clone, Copy)]
enum Pushed {
    Nothing,
    Value,
    /// The key and value of an entry of a map.
    Entry,
}

/// Appends the instructions of one function, and keeps track of how much of the stacks they use.
pub(crate) struct Emitter<'program, 'function> {
    function: OpenFunction<'program, 'function>,
    /// The number of temporaries on the operand stack at this point of the function.
    temporary_count: usize,
    /// What the function needs so far above its locals, the functions that it calls included.
    peak: StackLimit,
}

impl<'program, 'function> Emitter<'program, 'function> {
    /// Appends to `function`, which has no instructions yet.
    pub(crate) fn new(function: OpenFunction<'program, 'function>) -> Self {
        Self {
            function,
            temporary_count: 0,
            peak: StackLimit::OF_ONE_CALL,
        }
    }

    pub(crate) fn get_local(&mut self, slot: LocalSlot) {
        self.append(OpCode::GetLocal(slot), Arity::NONE, Pushed::Value);
    }

    pub(crate) fn set_local(&mut self, slot: LocalSlot) {
        self.append(OpCode::SetLocal(slot), Arity::ONE, Pushed::Nothing);
    }

    pub(crate) fn tee_local(&mut self, slot: LocalSlot) {
        self.append(OpCode::TeeLocal(slot), Arity::NONE, Pushed::Nothing);
    }

    /// Appends the application of `operation`, which evaluates the node at `node` of the function's body.
    pub(crate) fn call_builtin(&mut self, operation: BuiltinOperation, node: NodePosition) {
        self.record_effect(operation.arity(), Pushed::Value);
        self.function.emit_builtin(operation, node);
    }

    /// Appends the making of a struct, which evaluates the node at `node` of the function's body.
    pub(crate) fn make_struct(&mut self, field_count: Arity, node: NodePosition) {
        self.record_effect(field_count, Pushed::Value);
        self.function.emit_struct(field_count, node);
    }

    /// Like `make_struct`, for an enum value.
    pub(crate) fn make_enum(&mut self, variant_index: VariantIndex, payload_count: Arity, node: NodePosition) {
        self.record_effect(payload_count, Pushed::Value);
        self.function.emit_enum(variant_index, payload_count, node);
    }

    pub(crate) fn get_field(&mut self, part_index: PartIndex) {
        self.append(OpCode::GetField(part_index), Arity::ONE, Pushed::Value);
    }

    /// Like `make_struct`, for a list.
    pub(crate) fn make_list(&mut self, element_count: Arity, node: NodePosition) {
        self.record_effect(element_count, Pushed::Value);
        self.function.emit_list(element_count, node);
    }

    /// Appends the application of `operation`, which evaluates the node at `node` of the function's body.
    pub(crate) fn call_collection(&mut self, function: CollectionFunction, node: NodePosition) {
        self.record_effect(function.arity(), Pushed::Value);
        self.function.emit_collection(function, node);
    }

    /// Appends the removal of the first element of the list or set in `slot`, which pushes it.
    pub(crate) fn take_first_element(&mut self, slot: LocalSlot) {
        self.append(OpCode::TakeFirst(slot), Arity::NONE, Pushed::Value);
    }

    /// Appends the removal of the first entry of the map in `slot`, which pushes its key and value.
    pub(crate) fn take_first_entry(&mut self, slot: LocalSlot) {
        self.append(OpCode::TakeFirst(slot), Arity::NONE, Pushed::Entry);
    }

    pub(crate) fn start_loop(&self) -> LoopStart<'function> {
        self.function.start_loop()
    }

    pub(crate) fn jump_back(&mut self, loop_start: LoopStart<'function>) {
        self.function.emit_jump_back(loop_start);
    }

    pub(crate) fn emit_return(&mut self) {
        self.append(OpCode::Return, Arity::ONE, Pushed::Nothing);
    }

    pub(crate) fn emit_unreachable(&mut self) {
        self.append(OpCode::Unreachable, Arity::NONE, Pushed::Nothing);
    }

    /// Appends a jump, which `land_here` has to be given.
    pub(crate) fn jump(&mut self, kind: JumpKind) -> OpenJump<'function> {
        self.record_effect(kind.popped(), Pushed::Nothing);
        self.function.emit_jump(kind)
    }

    /// Appends an instruction that pops `popped` values and then pushes `pushed`.
    fn append(&mut self, instruction: OpCode, popped: Arity, pushed: Pushed) {
        self.record_effect(popped, pushed);
        self.function.emit(instruction);
    }

    /// Keeps count of an instruction that pops `popped` values and then pushes `pushed`.
    fn record_effect(&mut self, popped: Arity, pushed: Pushed) {
        let remaining: usize = popped.taken_from(self.temporary_count);
        self.temporary_count = match pushed {
            Pushed::Nothing => remaining,
            Pushed::Value => remaining + 1,
            Pushed::Entry => remaining + 2,
        };
        self.peak = self.peak.including_values(self.temporary_count);
    }

    pub(crate) fn push_constant(&mut self, value: Value) {
        let index: ConstantIndex = self.function.add_constant(value);
        self.append(OpCode::PushConstant(index), Arity::NONE, Pushed::Value);
    }

    /// Appends a call of `callee`, whose arguments are on the stack.
    pub(crate) fn call(&mut self, callee: FunctionIndex) {
        let requirement: CallRequirement = self.function.emit_call(callee);
        // The frame of the callee starts at its first argument.
        let below_callee: usize = requirement.parameter_count().taken_from(self.temporary_count);
        self.peak = self.peak.including_call(requirement.stack_limit(), below_callee);
        self.record_effect(requirement.parameter_count(), Pushed::Value);
    }

    pub(crate) fn land_here(&mut self, jump: OpenJump<'function>) {
        self.function.land_here(jump);
    }

    /// Takes the value on top off the count, without an instruction. It is for where control arrives from elsewhere,
    /// such as at the start of the other branch of an `if`.
    pub(crate) fn forget_value(&mut self) {
        self.temporary_count -= 1;
    }

    /// Ends the function, whose frame is of `layout`.
    pub(crate) fn finish(self, layout: FrameLayout) -> (EndedFunction<'function>, FunctionIndex) {
        let stack_limit: StackLimit = self.peak.above_locals(layout);
        self.function.end(layout, stack_limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use carbide_types::{Builtin, FunctionName, PrimitiveType};
    use carbide_vm::ProgramBuilder;

    impl Emitter<'_, '_> {
        /// A function without locals of its own, but for its parameters, with what `emit` appends.
        fn compiled(
            program: &mut ProgramBuilder,
            parameter_count: Arity,
            emit: impl FnOnce(&mut Emitter<'_, '_>),
        ) -> FunctionIndex {
            program.build_function(FunctionName::new("f").unwrap(), |function: OpenFunction<'_, '_>| {
                let mut emitter: Emitter<'_, '_> = Emitter::new(function);
                emit(&mut emitter);
                emitter.finish(FrameLayout::of_parameters(parameter_count))
            })
        }

        /// The limit of a program that runs what `emit` appends to a function without parameters.
        fn limit_of(mut program: ProgramBuilder, emit: impl FnOnce(&mut Emitter<'_, '_>)) -> StackLimit {
            let function: FunctionIndex = Emitter::compiled(&mut program, Arity::NONE, emit);
            program.finish(function).stack_limit()
        }

        fn push_constants(&mut self, count: u8) {
            for _ in 0..count {
                self.push_constant(Value::Void);
            }
        }
    }

    #[test]
    fn test_the_limit_has_room_for_the_most_values_at_once() {
        for count in [0, 1, 3] {
            let limit: StackLimit = Emitter::limit_of(ProgramBuilder::new(), |emitter: &mut Emitter<'_, '_>| {
                emitter.push_constants(count);
            });
            assert_eq!(limit, StackLimit::new(usize::from(count), 1));
        }
    }

    #[test]
    fn test_an_instruction_takes_its_operands_off_the_count() {
        let add: BuiltinOperation = BuiltinOperation::of(Builtin::Add, PrimitiveType::I32).unwrap();
        let limit: StackLimit = Emitter::limit_of(ProgramBuilder::new(), |emitter: &mut Emitter<'_, '_>| {
            emitter.push_constants(2);
            emitter.call_builtin(add, NodePosition::at(2));
            emitter.make_struct(Arity::ONE, NodePosition::at(3));
            emitter.push_constants(1);
        });
        assert_eq!(limit, StackLimit::new(2, 1));
    }

    #[test]
    fn test_the_values_of_the_branches_do_not_add_up() {
        let limit: StackLimit = Emitter::limit_of(ProgramBuilder::new(), |emitter: &mut Emitter<'_, '_>| {
            emitter.push_constants(2);
            // The condition is gone once the jump has popped it.
            let otherwise: OpenJump<'_> = emitter.jump(JumpKind::IfFalse);
            emitter.push_constants(1);
            let end: OpenJump<'_> = emitter.jump(JumpKind::Always);
            emitter.land_here(otherwise);
            emitter.forget_value();
            emitter.push_constants(1);
            emitter.land_here(end);
        });
        assert_eq!(limit, StackLimit::new(2, 1));
    }

    #[test]
    fn test_a_call_adds_what_its_callee_needs_to_what_lies_below_the_arguments() {
        let mut program: ProgramBuilder = ProgramBuilder::new();
        // It has its two arguments, and three values above them.
        let callee: FunctionIndex = Emitter::compiled(&mut program, Arity::TWO, |emitter: &mut Emitter<'_, '_>| {
            emitter.push_constants(3);
        });
        // Two of the four values are the arguments, so the callee starts above the other two.
        let limit: StackLimit = Emitter::limit_of(program, |emitter: &mut Emitter<'_, '_>| {
            emitter.push_constants(4);
            emitter.call(callee);
        });
        assert_eq!(limit, StackLimit::new(7, 2));
    }
}

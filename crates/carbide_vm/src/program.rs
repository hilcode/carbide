use crate::address::{ConstantIndex, FunctionIndex, InstructionAddress, JumpOffset, LocalSlot};
use crate::collection::CollectionCall;
use crate::error::{ExecutionError, VmError};
use crate::opcode::OpCode;
use crate::operation::BuiltinOperation;
use crate::value::Value;
use carbide_tree::NodePosition;
use carbide_types::{Arity, CollectionFunction, FunctionName, NodeLocation, VariantIndex};
use std::marker::PhantomData;

/// The most that running something can put on the stacks of the VM: values on the operand stack, which holds the
/// locals and temporaries of every active call, and calls that are active at once, the first one included.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StackLimit {
    value_count: usize,
    call_depth: usize,
}

impl StackLimit {
    /// What a call needs before it puts any value on the stack.
    pub const OF_ONE_CALL: Self = Self {
        value_count: 0,
        call_depth: 1,
    };

    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub const fn new(value_count: usize, call_depth: usize) -> Self {
        Self {
            value_count,
            call_depth,
        }
    }

    /// This limit, raised if need be to have room for `value_count` values.
    #[must_use]
    pub fn including_values(self, value_count: usize) -> Self {
        Self {
            value_count: self.value_count.max(value_count),
            ..self
        }
    }

    /// This limit of a caller, raised if need be to have room for a call that needs `callee`, and that starts when
    /// the caller has `values_below` values on the stack that are not arguments of the call.
    #[must_use]
    pub fn including_call(self, callee: Self, values_below: usize) -> Self {
        Self {
            value_count: self.value_count.max(values_below + callee.value_count),
            call_depth: self.call_depth.max(1 + callee.call_depth),
        }
    }

    /// This limit with room for the locals of a frame of `layout`, which lie below all the other values.
    #[must_use]
    pub const fn above_locals(self, layout: FrameLayout) -> Self {
        Self {
            value_count: layout.local_end.slots_before_added_to(self.value_count),
            ..self
        }
    }

    /// Whether another value fits on a stack that holds `value_count`.
    pub(crate) const fn allows_another_value(self, value_count: usize) -> bool {
        value_count < self.value_count
    }

    /// Whether another call can start when `call_depth` calls are active.
    pub(crate) const fn allows_another_call(self, call_depth: usize) -> bool {
        call_depth < self.call_depth
    }

    /// Makes room in the empty `values` for as many values as there can be.
    pub(crate) fn reserve_values<Item>(self, values: &mut Vec<Item>) {
        values.reserve_exact(self.value_count);
    }

    /// Makes room in the empty `frames` for as many calls as there can be.
    pub(crate) fn reserve_frames<Frame>(self, frames: &mut Vec<Frame>) {
        frames.reserve_exact(self.call_depth);
    }
}

/// The locals of a frame of a function: its parameters, and then its other variables.
#[derive(Debug, Clone, Copy)]
pub struct FrameLayout {
    parameter_count: Arity,
    /// The slot after the last local.
    local_end: LocalSlot,
}

impl FrameLayout {
    /// A frame whose only locals are the parameters.
    #[must_use]
    pub const fn of_parameters(parameter_count: Arity) -> Self {
        Self {
            parameter_count,
            local_end: LocalSlot::after_parameters(parameter_count),
        }
    }

    /// This frame with a local in every slot before `local_end`.
    ///
    /// # Panics
    ///
    /// If `local_end` comes before the end of the parameters.
    #[must_use]
    pub fn with_locals_before(self, local_end: LocalSlot) -> Self {
        assert!(
            local_end >= LocalSlot::after_parameters(self.parameter_count),
            "the locals of a frame include its parameters"
        );
        Self { local_end, ..self }
    }

    #[must_use]
    pub(crate) const fn parameter_count(self) -> Arity {
        self.parameter_count
    }

    #[must_use]
    pub(crate) const fn variable_count(self) -> usize {
        self.local_end.variables_before(self.parameter_count)
    }
}

/// When a jump is taken.
#[derive(Debug, Clone, Copy)]
pub enum JumpKind {
    Always,
    /// Pops a `Bool`, and jumps if it is `false`.
    IfFalse,
    /// Pops an enum value, and jumps unless it is this variant.
    UnlessVariant(VariantIndex),
    /// Pops a collection, and jumps if it is empty.
    IfEmpty,
}

impl JumpKind {
    /// How many values a jump of this kind takes off the stack, whether or not it is taken.
    #[must_use]
    pub const fn popped(self) -> Arity {
        match self {
            Self::Always => Arity::NONE,
            Self::IfFalse | Self::UnlessVariant(_) | Self::IfEmpty => Arity::ONE,
        }
    }

    const fn instruction(self, offset: JumpOffset) -> OpCode {
        match self {
            Self::Always => OpCode::Jump(offset),
            Self::IfFalse => OpCode::BranchIfFalse(offset),
            Self::UnlessVariant(variant_index) => OpCode::JumpUnlessVariant { variant_index, offset },
            Self::IfEmpty => OpCode::JumpIfEmpty(offset),
        }
    }
}

/// Tells the functions that are built apart. It is invariant in `'function`, so the compiler never takes the lifetime
/// of one function for that of another.
type FunctionBrand<'function> = PhantomData<fn(&'function ()) -> &'function ()>;

/// A jump that has been emitted, and has yet to be told where it lands.
#[derive(Debug)]
#[must_use = "a jump that never lands does nothing"]
pub struct OpenJump<'function> {
    address: InstructionAddress,
    kind: JumpKind,
    function: FunctionBrand<'function>,
}

/// Where a loop starts, for the jump that repeats it.
#[derive(Debug)]
pub struct LoopStart<'function> {
    address: InstructionAddress,
    function: FunctionBrand<'function>,
}

/// What a call of a function needs.
#[derive(Debug, Clone, Copy)]
pub struct CallRequirement {
    parameter_count: Arity,
    /// Counted from the first argument.
    stack_limit: StackLimit,
}

impl CallRequirement {
    /// How many arguments must be on the stack.
    #[must_use]
    pub const fn parameter_count(self) -> Arity {
        self.parameter_count
    }

    #[must_use]
    pub const fn stack_limit(self) -> StackLimit {
        self.stack_limit
    }
}

/// A function: its name, where it starts, how large its frame is, and what a call of it needs.
#[derive(Debug, Clone)]
pub(crate) struct FunctionEntry {
    name: FunctionName,
    start: InstructionAddress,
    layout: FrameLayout,
    stack_limit: StackLimit,
}

impl FunctionEntry {
    pub(crate) const fn start(&self) -> InstructionAddress {
        self.start
    }

    pub(crate) const fn layout(&self) -> FrameLayout {
        self.layout
    }
}

/// An instruction that can fail, and the node of the function's body that it evaluates.
#[derive(Debug, Clone, Copy)]
struct FailureSite {
    address: InstructionAddress,
    node: NodePosition,
}

/// The operation of a `CallBuiltin` instruction. Without the `test-support` feature only
/// `ProgramBuilder::emit_builtin` makes one, so every instruction that can fail has its node recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmittedBuiltin(BuiltinOperation);

impl EmittedBuiltin {
    /// The operand of the instruction that applies `operation`, for tests to compare instructions with.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub const fn of(operation: BuiltinOperation) -> Self {
        Self(operation)
    }

    pub(crate) const fn operation(self) -> BuiltinOperation {
        self.0
    }
}

/// The operation of a `CallCollection` instruction. Only `ProgramBuilder::emit_collection` makes one, so every
/// instruction that can fail has its node recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmittedCollection(CollectionFunction);

impl EmittedCollection {
    pub(crate) const fn function(self) -> CollectionFunction {
        self.0
    }
}

/// The number of parts of an instruction that builds a value. Only `ProgramBuilder` makes one, so every instruction that
/// can fail has its node recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmittedConstruction(Arity);

impl EmittedConstruction {
    pub(crate) const fn part_count(self) -> Arity {
        self.0
    }
}

/// The function of a `CallFunction` instruction. Without the `test-support` feature only `OpenFunction::emit_call`
/// makes one, so whoever emits a call is told what it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmittedCall(FunctionIndex);

impl EmittedCall {
    /// The operand of the instruction that calls `callee`, for tests to compare instructions with.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub const fn of(callee: FunctionIndex) -> Self {
        Self(callee)
    }

    pub(crate) const fn callee(self) -> FunctionIndex {
        self.0
    }
}

/// A function whose instructions are being emitted. It borrows its builder, so only one function is emitted at a
/// time.
///
/// `'function` is its own, so a jump can only land in the function that it was emitted in.
#[derive(Debug)]
pub struct OpenFunction<'builder, 'function> {
    builder: &'builder mut ProgramBuilder,
    name: FunctionName,
    start: InstructionAddress,
    /// The jumps that have yet to land.
    open_jump_count: usize,
    brand: FunctionBrand<'function>,
}

impl<'function> OpenFunction<'_, 'function> {
    pub fn add_constant(&mut self, value: Value) -> ConstantIndex {
        let index: ConstantIndex = ConstantIndex::next_in(&self.builder.constants);
        self.builder.constants.push(value);
        index
    }

    /// Appends an instruction.
    pub fn emit(&mut self, instruction: OpCode) {
        self.builder.instructions.push(instruction);
    }

    /// Appends a call of the function `callee`, and gives what the call needs.
    pub fn emit_call(&mut self, callee: FunctionIndex) -> CallRequirement {
        let entry: &FunctionEntry = callee.select(&self.builder.functions);
        let requirement: CallRequirement = CallRequirement {
            parameter_count: entry.layout.parameter_count(),
            stack_limit: entry.stack_limit,
        };
        self.emit(OpCode::CallFunction(EmittedCall(callee)));
        requirement
    }

    /// Appends the instruction that applies `operation`, which evaluates the node at `node` of the function's body.
    pub fn emit_builtin(&mut self, operation: BuiltinOperation, node: NodePosition) {
        if operation.can_fail() {
            self.record_failure_site(node);
        }
        self.emit(OpCode::CallBuiltin(EmittedBuiltin(operation)));
    }

    /// Like `emit_builtin`, for a built-in function on collections.
    pub fn emit_collection(&mut self, function: CollectionFunction, node: NodePosition) {
        if CollectionCall::can_fail(function) {
            self.record_failure_site(node);
        }
        self.emit(OpCode::CallCollection(EmittedCollection(function)));
    }

    /// Appends the instruction that makes a struct, which evaluates the node at `node` of the function's body.
    pub fn emit_struct(&mut self, field_count: Arity, node: NodePosition) {
        self.record_failure_site(node);
        self.emit(OpCode::MakeStruct(EmittedConstruction(field_count)));
    }

    /// Like `emit_struct`, for an enum value.
    pub fn emit_enum(&mut self, variant_index: VariantIndex, payload_count: Arity, node: NodePosition) {
        self.record_failure_site(node);
        self.emit(OpCode::MakeEnum {
            variant_index,
            payload_count: EmittedConstruction(payload_count),
        });
    }

    /// Like `emit_struct`, for a list.
    pub fn emit_list(&mut self, element_count: Arity, node: NodePosition) {
        self.record_failure_site(node);
        self.emit(OpCode::MakeList(EmittedConstruction(element_count)));
    }

    /// Records that the next instruction to be emitted can fail while it evaluates `node`.
    fn record_failure_site(&mut self, node: NodePosition) {
        let address: InstructionAddress = self.builder.next_address();
        self.builder.failure_sites.push(FailureSite { address, node });
    }

    /// Marks the next instruction to be emitted as the start of a loop.
    #[must_use]
    pub fn start_loop(&self) -> LoopStart<'function> {
        LoopStart {
            address: self.builder.next_address(),
            function: PhantomData,
        }
    }

    /// Appends the jump back to `loop_start`.
    pub fn emit_jump_back(&mut self, loop_start: LoopStart<'function>) {
        let offset: JumpOffset = self.builder.next_address().offset_back_to(loop_start.address);
        self.emit(OpCode::JumpBack(offset));
    }

    /// Appends a jump whose target is not known yet.
    pub fn emit_jump(&mut self, kind: JumpKind) -> OpenJump<'function> {
        let address: InstructionAddress = self.builder.next_address();
        self.emit(kind.instruction(JumpOffset::UNKNOWN));
        self.open_jump_count += 1;
        OpenJump {
            address,
            kind,
            function: PhantomData,
        }
    }

    /// Makes `jump` land on the next instruction to be emitted.
    pub fn land_here(&mut self, jump: OpenJump<'function>) {
        let landing: JumpOffset = jump.address.offset_to(self.builder.next_address());
        *jump.address.select_mut(&mut self.builder.instructions) = jump.kind.instruction(landing);
        self.open_jump_count -= 1;
    }

    /// Ends the function, whose frame is of `layout`, and a call of which needs stacks within `stack_limit`.
    ///
    /// # Panics
    ///
    /// If a jump of the function has not landed.
    pub fn end(self, layout: FrameLayout, stack_limit: StackLimit) -> (EndedFunction<'function>, FunctionIndex) {
        assert!(self.open_jump_count == 0, "every jump of a function lands");
        let index: FunctionIndex = FunctionIndex::next_in(&self.builder.functions);
        self.builder.functions.push(FunctionEntry {
            name: self.name,
            start: self.start,
            layout,
            stack_limit,
        });
        (EndedFunction { function: PhantomData }, index)
    }
}

/// Proof that the function `'function` has been ended, so that its instructions belong to it. Only
/// `OpenFunction::end` makes one.
#[derive(Debug)]
pub struct EndedFunction<'function> {
    function: FunctionBrand<'function>,
}

/// Collects the instructions, constants, and functions of a program.
#[derive(Debug, Default)]
pub struct ProgramBuilder {
    instructions: Vec<OpCode>,
    constants: Vec<Value>,
    functions: Vec<FunctionEntry>,
    /// In the order of their addresses.
    failure_sites: Vec<FailureSite>,
}

impl ProgramBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The address that the next instruction gets.
    fn next_address(&self) -> InstructionAddress {
        InstructionAddress::at(self.instructions.len())
    }

    /// Gives `build` the function `name`, whose instructions are those that it emits before it ends the function, and
    /// gives back what `build` returns along with the proof that it ended it.
    pub fn build_function<Output>(
        &mut self,
        name: FunctionName,
        build: impl for<'function> FnOnce(OpenFunction<'_, 'function>) -> (EndedFunction<'function>, Output),
    ) -> Output {
        let start: InstructionAddress = self.next_address();
        let (_, output): (EndedFunction<'_>, Output) = build(OpenFunction {
            builder: self,
            name,
            start,
            open_jump_count: 0,
            brand: PhantomData,
        });
        output
    }

    /// The program that runs the function `entry`.
    ///
    /// # Panics
    ///
    /// If `entry` takes parameters.
    #[must_use]
    pub fn finish(self, entry: FunctionIndex) -> Program {
        assert!(
            entry.select(&self.functions).layout.parameter_count() == Arity::NONE,
            "the entry function of a program takes no parameters"
        );
        Program {
            instructions: self.instructions,
            constants: self.constants,
            functions: self.functions,
            failure_sites: self.failure_sites,
            entry,
        }
    }
}

/// Linear bytecode, ready to run.
#[derive(Debug, Clone)]
pub struct Program {
    instructions: Vec<OpCode>,
    constants: Vec<Value>,
    functions: Vec<FunctionEntry>,
    failure_sites: Vec<FailureSite>,
    entry: FunctionIndex,
}

impl Program {
    /// The instructions of the functions, one function after the other.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn instructions(&self) -> &[OpCode] {
        &self.instructions
    }

    /// What the stacks of the VM must have room for to run the program.
    #[must_use]
    pub fn stack_limit(&self) -> StackLimit {
        self.entry_function().stack_limit
    }

    /// The failure with `error` of the instruction at `address`.
    ///
    /// # Panics
    ///
    /// If that instruction was not emitted as one that can fail.
    pub(crate) fn failure(&self, error: VmError, address: InstructionAddress) -> ExecutionError {
        let site: usize = self
            .failure_sites
            .binary_search_by_key(&address, |site: &FailureSite| site.address)
            .expect("an instruction that fails has its node recorded");
        // The last function that starts no later than the instruction.
        let functions_before: usize = self
            .functions
            .partition_point(|function: &FunctionEntry| function.start <= address);
        let function: &FunctionEntry = &self.functions[functions_before - 1];
        ExecutionError::new(
            error,
            NodeLocation::new(function.name.clone(), self.failure_sites[site].node),
        )
    }

    pub(crate) fn instruction(&self, address: InstructionAddress) -> OpCode {
        *address.select(&self.instructions)
    }

    pub(crate) fn constant(&self, index: ConstantIndex) -> &Value {
        index.select(&self.constants)
    }

    pub(crate) fn function(&self, index: FunctionIndex) -> &FunctionEntry {
        index.select(&self.functions)
    }

    pub(crate) fn entry_function(&self) -> &FunctionEntry {
        self.function(self.entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_a_stack_limit_grows_to_cover_values_calls_and_locals() {
        let limit: StackLimit = StackLimit::OF_ONE_CALL.including_values(3);
        assert_eq!(limit, StackLimit::new(3, 1));
        assert_eq!(limit.including_values(2), limit);
        let called: StackLimit = limit.including_call(StackLimit::new(4, 2), 1);
        assert_eq!(called, StackLimit::new(5, 3));
        assert_eq!(called.including_call(StackLimit::new(1, 1), 0), called);
        let layout: FrameLayout =
            FrameLayout::of_parameters(Arity::ONE).with_locals_before(LocalSlot::FIRST.next().next());
        assert_eq!(called.above_locals(layout), StackLimit::new(7, 3));
    }

    #[test]
    #[should_panic(expected = "the locals of a frame include its parameters")]
    fn test_a_frame_cannot_end_before_its_parameters_do() {
        let _ = FrameLayout::of_parameters(Arity::TWO).with_locals_before(LocalSlot::FIRST.next());
    }

    #[test]
    fn test_a_stack_limit_allows_no_more_than_it_has_room_for() {
        let limit: StackLimit = StackLimit::new(2, 1);
        assert!(limit.allows_another_value(1));
        assert!(!limit.allows_another_value(2));
        assert!(limit.allows_another_call(0));
        assert!(!limit.allows_another_call(1));
    }

    #[test]
    fn test_a_program_needs_the_stacks_of_its_entry_function() {
        let limits: [StackLimit; 3] = [StackLimit::new(1, 1), StackLimit::new(5, 2), StackLimit::new(3, 4)];
        for (position, expected) in limits.into_iter().enumerate() {
            let mut builder: ProgramBuilder = ProgramBuilder::new();
            let functions: Vec<FunctionIndex> = limits
                .into_iter()
                .map(|stack_limit: StackLimit| {
                    builder.build_function(FunctionName::new("f").unwrap(), |function: OpenFunction<'_, '_>| {
                        function.end(FrameLayout::of_parameters(Arity::NONE), stack_limit)
                    })
                })
                .collect();
            assert_eq!(builder.finish(functions[position]).stack_limit(), expected);
        }
    }

    #[test]
    #[should_panic(expected = "takes no parameters")]
    fn test_the_entry_function_of_a_program_cannot_take_parameters() {
        let mut builder: ProgramBuilder = ProgramBuilder::new();
        let entry: FunctionIndex =
            builder.build_function(FunctionName::new("f").unwrap(), |function: OpenFunction<'_, '_>| {
                function.end(FrameLayout::of_parameters(Arity::ONE), StackLimit::new(1, 1))
            });
        let _ = builder.finish(entry);
    }

    #[test]
    fn test_only_a_jump_that_tests_something_pops_it() {
        assert_eq!(JumpKind::Always.popped(), Arity::NONE);
        assert_eq!(JumpKind::IfFalse.popped(), Arity::ONE);
        assert_eq!(JumpKind::UnlessVariant(VariantIndex::at(1)).popped(), Arity::ONE);
    }

    #[test]
    #[should_panic(expected = "every jump of a function lands")]
    fn test_a_function_cannot_end_before_all_of_its_jumps_have_landed() {
        let mut builder: ProgramBuilder = ProgramBuilder::new();
        builder.build_function(FunctionName::new("f").unwrap(), |mut function: OpenFunction<'_, '_>| {
            let landed: OpenJump<'_> = function.emit_jump(JumpKind::Always);
            let _never_landed: OpenJump<'_> = function.emit_jump(JumpKind::Always);
            function.land_here(landed);
            function.end(FrameLayout::of_parameters(Arity::NONE), StackLimit::OF_ONE_CALL)
        });
    }

    #[test]
    fn test_every_kind_of_jump_lands_on_the_next_instruction() {
        let mut builder: ProgramBuilder = ProgramBuilder::new();
        builder.build_function(FunctionName::new("f").unwrap(), |mut function: OpenFunction<'_, '_>| {
            let jump: OpenJump<'_> = function.emit_jump(JumpKind::Always);
            let branch: OpenJump<'_> = function.emit_jump(JumpKind::IfFalse);
            let test: OpenJump<'_> = function.emit_jump(JumpKind::UnlessVariant(VariantIndex::at(1)));
            function.emit(OpCode::Return);
            function.land_here(jump);
            function.land_here(branch);
            function.land_here(test);
            function.end(FrameLayout::of_parameters(Arity::NONE), StackLimit::OF_ONE_CALL)
        });
        let target: InstructionAddress = builder.next_address();
        let offset: fn(usize, InstructionAddress) -> JumpOffset =
            |position: usize, target: InstructionAddress| InstructionAddress::at(position).offset_to(target);
        assert_eq!(
            builder.instructions[..3],
            [
                OpCode::Jump(offset(0, target)),
                OpCode::BranchIfFalse(offset(1, target)),
                OpCode::JumpUnlessVariant {
                    variant_index: VariantIndex::at(1),
                    offset: offset(2, target),
                },
            ]
        );
    }
}

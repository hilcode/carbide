use carbide_vm::OpCode;

/// A call that a function makes, and how much of the operand stack lies below the arguments of the call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CallSite {
    callee_index: u32,
    stack_depth_below_arguments: usize,
}

impl CallSite {
    pub(crate) fn new(callee_index: u32, stack_depth_below_arguments: usize) -> Self {
        Self {
            callee_index,
            stack_depth_below_arguments,
        }
    }

    pub(crate) fn callee_index(&self) -> u32 {
        self.callee_index
    }

    pub(crate) fn stack_depth_below_arguments(&self) -> usize {
        self.stack_depth_below_arguments
    }
}

/// Collects the instructions of one function, and tracks how many temporaries they have on the operand stack.
pub(crate) struct Emitter {
    instructions: Vec<OpCode>,
    depth: usize,
    peak_depth: usize,
    call_sites: Vec<CallSite>,
}

impl Emitter {
    pub(crate) fn new() -> Self {
        Self {
            instructions: Vec::new(),
            depth: 0,
            peak_depth: 0,
            call_sites: Vec::new(),
        }
    }

    /// The number of temporaries on the operand stack at this point of the function.
    pub(crate) fn depth(&self) -> usize {
        self.depth
    }

    /// Declares that the stack holds `depth` temporaries at this point, such as at the start of the other branch of
    /// an `if`, where the code of the first branch does not count.
    pub(crate) fn set_depth(&mut self, depth: usize) {
        self.depth = depth;
    }

    /// Appends an instruction that pops `popped` values and then pushes `pushed` values. Returns its position.
    pub(crate) fn emit(&mut self, instruction: OpCode, popped: usize, pushed: usize) -> usize {
        self.depth = self.depth - popped + pushed;
        self.peak_depth = self.peak_depth.max(self.depth);
        self.instructions.push(instruction);
        self.instructions.len() - 1
    }

    /// Appends a call, whose `argument_count` arguments are on the stack.
    pub(crate) fn emit_call(&mut self, callee_index: u32, argument_count: usize) {
        self.emit_calls(OpCode::CallFunction(callee_index), callee_index, argument_count);
    }

    /// Appends an instruction that pops `popped` values, calls the function `callee_index` any number of times with
    /// arguments of its own, and pushes one result. The callee's arguments start where the popped values did.
    pub(crate) fn emit_calls(&mut self, instruction: OpCode, callee_index: u32, popped: usize) {
        self.call_sites.push(CallSite::new(callee_index, self.depth - popped));
        self.emit(instruction, popped, 1);
    }

    /// Makes the jump at `position` land on the next instruction to be emitted.
    pub(crate) fn patch_jump(&mut self, position: usize) {
        let skipped: usize = self.instructions.len() - position - 1;
        let offset: u32 = u32::try_from(skipped).expect("a function has at most `u32::MAX` instructions");
        self.instructions[position] = match self.instructions[position] {
            OpCode::Jump(_) => OpCode::Jump(offset),
            OpCode::BranchIfFalse(_) => OpCode::BranchIfFalse(offset),
            OpCode::JumpUnlessVariant { variant_index, .. } => OpCode::JumpUnlessVariant { variant_index, offset },
            other => panic!("{other:?} is not a jump"),
        };
    }

    pub(crate) fn into_parts(self) -> (Vec<OpCode>, usize, Vec<CallSite>) {
        (self.instructions, self.peak_depth, self.call_sites)
    }
}

#[cfg(test)]
mod tests {
    use super::{CallSite, Emitter};
    use carbide_types::VariantIndex;
    use carbide_vm::OpCode;

    fn emitter() -> Emitter {
        Emitter::new()
    }

    #[test]
    fn test_depth_and_peak_follow_the_stack_effects() {
        let mut emitter: Emitter = emitter();
        assert_eq!(emitter.emit(OpCode::PushConstant(0), 0, 1), 0);
        assert_eq!(emitter.emit(OpCode::PushConstant(1), 0, 1), 1);
        assert_eq!(emitter.depth(), 2);
        emitter.emit(OpCode::MakeStruct(2), 2, 1);
        assert_eq!(emitter.depth(), 1);
        emitter.set_depth(0);
        assert_eq!(emitter.depth(), 0);
        let (instructions, peak_depth, call_sites): (Vec<OpCode>, usize, Vec<CallSite>) = emitter.into_parts();
        assert_eq!(instructions.len(), 3);
        assert_eq!(peak_depth, 2);
        assert!(call_sites.is_empty());
    }

    #[test]
    fn test_call_sites_record_the_depth_below_the_arguments() {
        let mut emitter: Emitter = emitter();
        emitter.emit(OpCode::PushConstant(0), 0, 1);
        emitter.emit(OpCode::PushConstant(1), 0, 1);
        emitter.emit(OpCode::PushConstant(2), 0, 1);
        emitter.emit_call(4, 2);
        assert_eq!(emitter.depth(), 2);
        let (_, _, call_sites): (Vec<OpCode>, usize, Vec<CallSite>) = emitter.into_parts();
        assert_eq!(call_sites.len(), 1);
        assert_eq!(call_sites[0].callee_index(), 4);
        assert_eq!(call_sites[0].stack_depth_below_arguments(), 1);
    }

    #[test]
    fn test_repeated_calls_start_where_the_popped_values_did() {
        let mut emitter: Emitter = emitter();
        emitter.emit(OpCode::PushConstant(0), 0, 1);
        emitter.emit(OpCode::PushConstant(1), 0, 1);
        emitter.emit(OpCode::PushConstant(2), 0, 1);
        emitter.emit_calls(OpCode::FoldFunction(7), 7, 2);
        assert_eq!(emitter.depth(), 2);
        let (instructions, _, call_sites): (Vec<OpCode>, usize, Vec<CallSite>) = emitter.into_parts();
        assert_eq!(instructions[3], OpCode::FoldFunction(7));
        assert_eq!(call_sites, vec![CallSite::new(7, 1)]);
    }

    #[test]
    fn test_patching_each_kind_of_jump() {
        let mut emitter: Emitter = emitter();
        let jump: usize = emitter.emit(OpCode::Jump(0), 0, 0);
        let branch: usize = emitter.emit(OpCode::BranchIfFalse(0), 0, 0);
        let variant: usize = emitter.emit(
            OpCode::JumpUnlessVariant {
                variant_index: VariantIndex::for_test(3),
                offset: 0,
            },
            0,
            0,
        );
        emitter.emit(OpCode::Return, 0, 0);
        for position in [jump, branch, variant] {
            emitter.patch_jump(position);
        }
        let (instructions, _, _): (Vec<OpCode>, usize, Vec<CallSite>) = emitter.into_parts();
        assert_eq!(instructions[0], OpCode::Jump(3));
        assert_eq!(instructions[1], OpCode::BranchIfFalse(2));
        assert_eq!(
            instructions[2],
            OpCode::JumpUnlessVariant {
                variant_index: VariantIndex::for_test(3),
                offset: 1
            }
        );
    }

    #[test]
    #[should_panic(expected = "is not a jump")]
    fn test_patching_another_instruction_panics() {
        let mut emitter: Emitter = emitter();
        let position: usize = emitter.emit(OpCode::Return, 0, 0);
        emitter.patch_jump(position);
    }
}

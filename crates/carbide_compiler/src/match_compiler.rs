use crate::emitter::Emitter;
use crate::local_scope::LocalScope;
use carbide_ast::{ConstructorKind, MatchPattern, MatchPatternKind, MatchPatternRef, VariableName};
use carbide_types::{PartIndex, VariantIndex};
use carbide_vm::{JumpKind, LocalSlot, OpenJump};

/// Where the value is that a node of a pattern has to match.
#[derive(Debug, Clone, Copy)]
enum Matched {
    /// In a slot already.
    Slot(LocalSlot),
    /// A part of the value in a slot.
    Part { parent: LocalSlot, part_index: PartIndex },
}

/// A node of a pattern that is still to be tested.
type PendingPattern<'module> = (MatchPatternRef<'module>, Matched);

/// Where an arm is among the arms of its `match`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArmPosition {
    BeforeLast,
    Last,
}

/// The state of one `match` while its arms are compiled. The arms are tried in order, and each one that does not
/// match jumps to the next.
pub(crate) struct MatchCompiler<'module, 'function> {
    scrutinee: LocalSlot,
    /// The variables that the pattern of the current arm has brought into scope.
    bound_names: Vec<&'module VariableName>,
    /// The jumps of the current arm that are taken if it does not match.
    failures: Vec<OpenJump<'function>>,
    /// The jumps from the ends of the arms past the `match`.
    exits: Vec<OpenJump<'function>>,
}

impl<'module, 'function> MatchCompiler<'module, 'function> {
    /// Moves the scrutinee, which is on the stack, into a slot.
    pub(crate) fn start(emitter: &mut Emitter<'_, 'function>, scope: &mut LocalScope<'_>) -> Self {
        let scrutinee: LocalSlot = scope.reserve();
        emitter.set_local(scrutinee);
        Self {
            scrutinee,
            bound_names: Vec::new(),
            failures: Vec::new(),
            exits: Vec::new(),
        }
    }

    /// Tests whether the scrutinee matches `pattern`, and binds its variables. A variable names the slot that holds
    /// the part that it matches, so a part is only copied to a slot if it is bound to a variable or has parts of its
    /// own to test.
    pub(crate) fn test(
        &mut self,
        emitter: &mut Emitter<'_, 'function>,
        scope: &mut LocalScope<'module>,
        pattern: &'module MatchPattern,
    ) {
        let mut pending: Vec<PendingPattern<'module>> = vec![(pattern.root(), Matched::Slot(self.scrutinee))];
        while let Some((node, matched)) = pending.pop() {
            match node.kind() {
                MatchPatternKind::Binding(name) => {
                    let slot: LocalSlot = Self::keep(emitter, scope, matched);
                    scope.alias(name, slot);
                    self.bound_names.push(name);
                }
                // A value of a new-type is the value that it wraps.
                MatchPatternKind::Constructor(ConstructorKind::NewType) => {
                    pending.extend(
                        node.children()
                            .map(|wrapped: MatchPatternRef<'module>| (wrapped, matched)),
                    );
                }
                MatchPatternKind::Constructor(ConstructorKind::Struct) => {
                    if node.children().len() > 0 {
                        let slot: LocalSlot = Self::keep(emitter, scope, matched);
                        Self::push_parts(node, slot, &mut pending);
                    }
                }
                MatchPatternKind::Constructor(ConstructorKind::Variant(variant_index)) => {
                    self.test_variant(emitter, scope, *variant_index, node, matched, &mut pending);
                }
            }
        }
    }

    /// The slot that holds the matched value, which it is copied to if it is not in one.
    fn keep(emitter: &mut Emitter<'_, 'function>, scope: &mut LocalScope<'_>, matched: Matched) -> LocalSlot {
        match matched {
            Matched::Slot(slot) => slot,
            Matched::Part { parent, part_index } => {
                Self::load_part(emitter, parent, part_index);
                let slot: LocalSlot = scope.reserve();
                emitter.set_local(slot);
                slot
            }
        }
    }

    fn load_part(emitter: &mut Emitter<'_, 'function>, parent: LocalSlot, part_index: PartIndex) {
        emitter.get_local(parent);
        emitter.get_field(part_index);
    }

    fn test_variant(
        &mut self,
        emitter: &mut Emitter<'_, 'function>,
        scope: &mut LocalScope<'_>,
        variant_index: VariantIndex,
        node: MatchPatternRef<'module>,
        matched: Matched,
        pending: &mut Vec<PendingPattern<'module>>,
    ) {
        match matched {
            Matched::Slot(slot) => {
                emitter.get_local(slot);
                Self::push_parts(node, slot, pending);
            }
            Matched::Part { parent, part_index } => {
                Self::load_part(emitter, parent, part_index);
                if node.children().len() > 0 {
                    let slot: LocalSlot = scope.reserve();
                    emitter.tee_local(slot);
                    Self::push_parts(node, slot, pending);
                }
            }
        }
        self.failures.push(emitter.jump(JumpKind::UnlessVariant(variant_index)));
    }

    /// Leaves the parts of the value in `slot` to be tested, from left to right.
    fn push_parts(node: MatchPatternRef<'module>, slot: LocalSlot, pending: &mut Vec<PendingPattern<'module>>) {
        let first: usize = pending.len();
        pending.extend(node.children().zip(PartIndex::all()).map(
            |(part, part_index): (MatchPatternRef<'module>, PartIndex)| {
                (
                    part,
                    Matched::Part {
                        parent: slot,
                        part_index,
                    },
                )
            },
        ));
        pending[first..].reverse();
    }

    /// Ends an arm, whose body has left its value on the stack. The last arm cannot fail to match when every arm
    /// before it did, which the checker has proven.
    pub(crate) fn end_arm(
        &mut self,
        emitter: &mut Emitter<'_, 'function>,
        scope: &mut LocalScope<'module>,
        position: ArmPosition,
    ) {
        for name in self.bound_names.drain(..) {
            scope.forget(name);
        }
        scope.release_after(self.scrutinee);
        if position == ArmPosition::Last && self.failures.is_empty() {
            return;
        }
        self.exits.push(emitter.jump(JumpKind::Always));
        for failure in self.failures.drain(..) {
            emitter.land_here(failure);
        }
        match position {
            ArmPosition::Last => emitter.emit_unreachable(),
            // The next arm starts without the value of this one.
            ArmPosition::BeforeLast => emitter.forget_value(),
        }
    }

    pub(crate) fn finish(self, emitter: &mut Emitter<'_, 'function>, scope: &mut LocalScope<'_>) {
        for exit in self.exits {
            emitter.land_here(exit);
        }
        scope.release_from(self.scrutinee);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::Compiler;
    use carbide_ast::{NodeKind, NodeRef};
    use carbide_checker::Module;
    use carbide_types::{Arity, FunctionName};
    use carbide_vm::{FrameLayout, FunctionIndex, OpCode, OpenFunction, Program, ProgramBuilder, Value};

    const TYPES: &str = "(struct Pair (left Int32) (right Int32)) (enum Light (Red) (Green))";

    impl MatchCompiler<'_, '_> {
        /// A module whose only function has a `match` as its body.
        fn module_with(body: &str) -> Module {
            Compiler::check(&format!("{TYPES} (function main () Int32 {body})"))
        }

        fn patterns_of(module: &Module) -> &[MatchPattern] {
            module.functions()[0]
                .body()
                .node_refs()
                .find_map(|node: NodeRef<'_>| match node.kind() {
                    NodeKind::Match(patterns) => Some(&patterns[..]),
                    _ => None,
                })
                .expect("the body has a `match`")
        }

        /// A program whose only function is what `emit` appends.
        fn program_of<'module>(emit: impl FnOnce(&mut Emitter<'_, '_>, &mut LocalScope<'module>)) -> Program {
            let mut builder: ProgramBuilder = ProgramBuilder::new();
            let name: FunctionName = FunctionName::new("main").unwrap();
            let function: FunctionIndex = builder.build_function(name, |function: OpenFunction<'_, '_>| {
                let mut emitter: Emitter<'_, '_> = Emitter::new(function);
                let mut scope: LocalScope<'module> = LocalScope::new();
                emit(&mut emitter, &mut scope);
                let layout: FrameLayout = scope.frame_layout(Arity::NONE);
                emitter.finish(layout)
            });
            builder.finish(function)
        }

        fn variable(text: &str) -> VariableName {
            VariableName::new(text).unwrap()
        }
    }

    #[test]
    fn test_a_variable_for_the_whole_value_names_the_slot_of_the_scrutinee() {
        let module: Module = MatchCompiler::module_with("(match 1i32 (value value))");
        let program: Program =
            MatchCompiler::program_of(|emitter: &mut Emitter<'_, '_>, scope: &mut LocalScope<'_>| {
                emitter.push_constant(Value::Int(1));
                let mut matcher: MatchCompiler<'_, '_> = MatchCompiler::start(emitter, scope);
                matcher.test(emitter, scope, &MatchCompiler::patterns_of(&module)[0]);
                assert_eq!(scope.slot_of(&MatchCompiler::variable("value")), LocalSlot::FIRST);
                emitter.push_constant(Value::Int(2));
                matcher.end_arm(emitter, scope, ArmPosition::Last);
                assert!(!scope.is_in_scope(&MatchCompiler::variable("value")));
                matcher.finish(emitter, scope);
                assert_eq!(scope.reserve(), LocalSlot::FIRST);
            });
        // The two constants are the scrutinee and the body.
        assert_eq!(program.instructions().len(), 3);
        assert_eq!(program.instructions()[1], OpCode::SetLocal(LocalSlot::FIRST));
    }

    #[test]
    fn test_parts_are_copied_from_left_to_right_and_their_names_end_with_the_arm() {
        let module: Module = MatchCompiler::module_with("(match (Pair 1i32 2i32) ((Pair first second) first))");
        let scrutinee: LocalSlot = LocalSlot::FIRST;
        let first: LocalSlot = scrutinee.next();
        let second: LocalSlot = first.next();
        let program: Program =
            MatchCompiler::program_of(|emitter: &mut Emitter<'_, '_>, scope: &mut LocalScope<'_>| {
                emitter.push_constant(Value::Void);
                let mut matcher: MatchCompiler<'_, '_> = MatchCompiler::start(emitter, scope);
                matcher.test(emitter, scope, &MatchCompiler::patterns_of(&module)[0]);
                assert_eq!(scope.slot_of(&MatchCompiler::variable("first")), first);
                assert_eq!(scope.slot_of(&MatchCompiler::variable("second")), second);
                emitter.push_constant(Value::Int(0));
                matcher.end_arm(emitter, scope, ArmPosition::Last);
                assert!(!scope.is_in_scope(&MatchCompiler::variable("first")));
                assert!(!scope.is_in_scope(&MatchCompiler::variable("second")));
                assert_eq!(scope.reserve(), first);
            });
        let parts: Vec<PartIndex> = PartIndex::all().take(2).collect();
        assert_eq!(
            program.instructions()[1..8],
            [
                OpCode::SetLocal(scrutinee),
                OpCode::GetLocal(scrutinee),
                OpCode::GetField(parts[0]),
                OpCode::SetLocal(first),
                OpCode::GetLocal(scrutinee),
                OpCode::GetField(parts[1]),
                OpCode::SetLocal(second),
            ]
        );
    }

    #[test]
    fn test_only_the_last_arm_is_followed_by_unreachable_code() {
        let module: Module = MatchCompiler::module_with("(match Light::Red (Light::Red 1i32) (Light::Green 2i32))");
        let program: Program =
            MatchCompiler::program_of(|emitter: &mut Emitter<'_, '_>, scope: &mut LocalScope<'_>| {
                emitter.push_constant(Value::Void);
                let mut matcher: MatchCompiler<'_, '_> = MatchCompiler::start(emitter, scope);
                for (pattern, position) in MatchCompiler::patterns_of(&module)
                    .iter()
                    .zip([ArmPosition::BeforeLast, ArmPosition::Last])
                {
                    matcher.test(emitter, scope, pattern);
                    emitter.push_constant(Value::Int(0));
                    matcher.end_arm(emitter, scope, position);
                }
                matcher.finish(emitter, scope);
            });
        // After the scrutinee come, for each arm, the test, the body, and the jump past the `match`.
        assert!(matches!(
            program.instructions()[2..],
            [
                OpCode::GetLocal(_),
                OpCode::JumpUnlessVariant { .. },
                OpCode::PushConstant(_),
                OpCode::Jump(_),
                OpCode::GetLocal(_),
                OpCode::JumpUnlessVariant { .. },
                OpCode::PushConstant(_),
                OpCode::Jump(_),
                OpCode::Unreachable,
            ]
        ));
    }
}

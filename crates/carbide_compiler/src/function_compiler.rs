use crate::collection_type::CollectionType;
use crate::emitter::Emitter;
use crate::local_scope::LocalScope;
use crate::loop_compiler::{ElementShape, LoopCompiler};
use crate::match_compiler::{ArmPosition, MatchCompiler};
use carbide_ast::{
    Callee, ConstructorKind, FunctionDefinition, MatchPattern, NodeKind, NodeRef, ParameterDefinition, VariableName,
};
use carbide_checker::Module;
use carbide_tree::NodePosition;
use carbide_types::CollectionFunction;
use carbide_types::{Arity, Builtin, FunctionName, PartIndex, PrimitiveType, TypeId, TypeKind, VariantIndex};
use carbide_vm::{
    BuiltinOperation, EndedFunction, FrameLayout, FunctionIndex, JumpKind, LocalSlot, OpenFunction, OpenJump,
    ProgramBuilder, Value,
};
use std::collections::HashMap;

/// Work that remains when compiling a body.
enum Task<'module> {
    /// Compile an expression, which leaves its value on the stack.
    Node(NodeRef<'module>),
    /// Put a `Bool` on the stack.
    Bool(bool),
    /// Apply a built-in function to the arguments on the stack.
    CallBuiltin(BuiltinOperation, NodePosition),
    /// Make a struct of the fields on the stack.
    MakeStruct(Arity, NodePosition),
    /// Make a variant of an enum from the payload on the stack.
    MakeEnum {
        variant_index: VariantIndex,
        payload_count: Arity,
        position: NodePosition,
    },
    /// Replace the value on the stack by one of its parts.
    GetField(PartIndex),
    /// Call a function with the arguments on the stack.
    Call(FunctionIndex),
    /// Give the value on the stack a name.
    Bind(&'module VariableName),
    /// End the scope of a name.
    Unbind(&'module VariableName),
    /// Skip the consequent of a branch unless the condition holds.
    Condition,
    /// Skip the alternative of a branch, which starts here.
    Alternative,
    /// End a branch.
    Join,
    /// Keep the scrutinee of a `match` in a slot.
    Scrutinee,
    /// Test the pattern of an arm.
    Arm(&'module MatchPattern),
    /// End an arm.
    ArmEnd(ArmPosition),
    /// End a `match`.
    MatchEnd,
    /// Make a list of the elements on the stack.
    MakeList(Arity, NodePosition),
    /// Apply a built-in function on collections to the arguments on the stack.
    CallCollection(CollectionFunction, NodePosition),
    /// Map the list on the stack. The node is the `map`.
    Map(NodeRef<'module>, &'module Callee),
    /// Fold the collection on the stack into the value below it. The node is the `fold`.
    Fold(NodeRef<'module>, &'module Callee),
}

/// Compiles the body of one function.
pub(crate) struct FunctionCompiler<'module, 'program, 'function> {
    module: &'module Module,
    /// The functions before this one.
    callees: &'program HashMap<&'module FunctionName, FunctionIndex>,
    emitter: Emitter<'program, 'function>,
    scope: LocalScope<'module>,
    /// The jumps of the enclosing branches that have yet to land.
    open_jumps: Vec<OpenJump<'function>>,
    /// The enclosing `match`es.
    matches: Vec<MatchCompiler<'module, 'function>>,
}

impl<'module, 'program, 'function> FunctionCompiler<'module, 'program, 'function> {
    /// Appends the instructions of `function` to `program`.
    pub(crate) fn compile(
        module: &'module Module,
        callees: &HashMap<&'module FunctionName, FunctionIndex>,
        program: &mut ProgramBuilder,
        function: &'module FunctionDefinition,
    ) -> FunctionIndex {
        program.build_function(function.name().clone(), |open_function: OpenFunction<'_, '_>| {
            FunctionCompiler::compile_into(module, callees, open_function, function)
        })
    }

    /// Appends the instructions of `function` to `open_function`, and ends it.
    fn compile_into(
        module: &'module Module,
        callees: &'program HashMap<&'module FunctionName, FunctionIndex>,
        open_function: OpenFunction<'program, 'function>,
        function: &'module FunctionDefinition,
    ) -> (EndedFunction<'function>, FunctionIndex) {
        let mut compiler: Self = Self {
            module,
            callees,
            emitter: Emitter::new(open_function),
            scope: LocalScope::new(),
            open_jumps: Vec::new(),
            matches: Vec::new(),
        };
        let parameters: &[ParameterDefinition] = function.signature().parameters();
        for parameter in parameters {
            compiler.scope.declare(parameter.name());
        }
        compiler.compile_body(function.body().root());
        compiler.emitter.emit_return();
        let layout: FrameLayout = compiler.scope.frame_layout(Arity::of(parameters.len()));
        compiler.emitter.finish(layout)
    }

    fn compile_body(&mut self, root: NodeRef<'module>) {
        // The last task is the next one, so tasks are pushed in the reverse of the order in which they are done.
        let mut pending: Vec<Task<'module>> = vec![Task::Node(root)];
        while let Some(task) = pending.pop() {
            match task {
                Task::Node(node) => self.enter(node, &mut pending),
                Task::Bool(value) => self.emitter.push_constant(Value::Bool(value)),
                Task::CallBuiltin(operation, position) => self.emitter.call_builtin(operation, position),
                Task::MakeStruct(field_count, position) => self.emitter.make_struct(field_count, position),
                Task::MakeEnum {
                    variant_index,
                    payload_count,
                    position,
                } => self.emitter.make_enum(variant_index, payload_count, position),
                Task::GetField(part_index) => self.emitter.get_field(part_index),
                Task::Call(callee) => self.emitter.call(callee),
                Task::Bind(name) => {
                    let slot: LocalSlot = self.scope.declare(name);
                    self.emitter.set_local(slot);
                }
                Task::Unbind(name) => self.scope.end_declaration(name),
                Task::Condition => {
                    let jump: OpenJump<'function> = self.emitter.jump(JumpKind::IfFalse);
                    self.open_jumps.push(jump);
                }
                Task::Alternative => {
                    let past_alternative: OpenJump<'function> = self.emitter.jump(JumpKind::Always);
                    self.land_open_jump();
                    self.open_jumps.push(past_alternative);
                    // The alternative starts without the value of the consequent.
                    self.emitter.forget_value();
                }
                Task::Join => self.land_open_jump(),
                Task::Scrutinee => {
                    let matcher: MatchCompiler<'module, 'function> =
                        MatchCompiler::start(&mut self.emitter, &mut self.scope);
                    self.matches.push(matcher);
                }
                Task::Arm(pattern) => {
                    let matcher: &mut MatchCompiler<'module, 'function> =
                        self.matches.last_mut().expect("an arm is in a `match`");
                    matcher.test(&mut self.emitter, &mut self.scope, pattern);
                }
                Task::ArmEnd(position) => {
                    let matcher: &mut MatchCompiler<'module, 'function> =
                        self.matches.last_mut().expect("an arm is in a `match`");
                    matcher.end_arm(&mut self.emitter, &mut self.scope, position);
                }
                Task::MakeList(element_count, position) => self.emitter.make_list(element_count, position),
                Task::CallCollection(function, position) => self.emitter.call_collection(function, position),
                Task::Map(node, callee) => self.compile_map(node, callee),
                Task::Fold(node, callee) => self.compile_fold(node, callee),
                Task::MatchEnd => {
                    let matcher: MatchCompiler<'module, 'function> = self.matches.pop().expect("a `match` is open");
                    matcher.finish(&mut self.emitter, &mut self.scope);
                }
            }
        }
    }

    fn land_open_jump(&mut self) {
        let jump: OpenJump<'function> = self.open_jumps.pop().expect("a branch is open");
        self.emitter.land_here(jump);
    }

    /// Emits what comes before the children of `node`, and leaves the rest on `pending`.
    fn enter(&mut self, node: NodeRef<'module>, pending: &mut Vec<Task<'module>>) {
        let children: Vec<NodeRef<'module>> = node.children().collect();
        let part_count: Arity = Arity::of(children.len());
        let after_children: Task<'module> = match node.kind() {
            NodeKind::Literal(literal_value) => return self.emitter.push_constant(Value::from(literal_value)),
            NodeKind::Variable(name) => {
                self.emitter.get_local(self.scope.slot_of(name));
                return;
            }
            NodeKind::Call(Callee::Function(name)) => Task::Call(self.callees[name]),
            // The second operand of `and` and `or` is only evaluated if the first does not decide the result.
            NodeKind::Call(Callee::Builtin(Builtin::And)) => {
                return Self::branch(pending, children[0], Task::Node(children[1]), Task::Bool(false));
            }
            NodeKind::Call(Callee::Builtin(Builtin::Or)) => {
                return Self::branch(pending, children[0], Task::Bool(true), Task::Node(children[1]));
            }
            NodeKind::Call(Callee::Builtin(builtin)) => {
                Task::CallBuiltin(self.builtin_operation(*builtin, children[0].type_id()), node.position())
            }
            NodeKind::Call(Callee::Collection(function)) => Task::CallCollection(*function, node.position()),
            NodeKind::List => Task::MakeList(part_count, node.position()),
            NodeKind::Empty => {
                let empty: Value = CollectionType::empty(&self.module.type_kind(node.type_id()));
                return self.emitter.push_constant(empty);
            }
            NodeKind::Map(callee) => Task::Map(node, callee),
            NodeKind::Fold(callee) => Task::Fold(node, callee),
            NodeKind::Construct(ConstructorKind::Struct) => Task::MakeStruct(part_count, node.position()),
            NodeKind::Construct(ConstructorKind::Variant(variant_index)) => Task::MakeEnum {
                variant_index: *variant_index,
                payload_count: part_count,
                position: node.position(),
            },
            // A value of a new-type is the value that it wraps, so there is nothing to do with it.
            NodeKind::Construct(ConstructorKind::NewType) => return pending.push(Task::Node(children[0])),
            NodeKind::FieldAccess(field_index) => Task::GetField(PartIndex::from(*field_index)),
            // The children are the value and the body.
            NodeKind::Let(name) => {
                return pending.extend([
                    Task::Unbind(name),
                    Task::Node(children[1]),
                    Task::Bind(name),
                    Task::Node(children[0]),
                ]);
            }
            // The children are the condition, the consequent, and the alternative.
            NodeKind::If => {
                return Self::branch(pending, children[0], Task::Node(children[1]), Task::Node(children[2]));
            }
            NodeKind::Match(patterns) => return Self::enter_match(pending, patterns, children),
        };
        pending.push(after_children);
        pending.extend(children.into_iter().rev().map(Task::Node));
    }

    /// Appends the loop that turns the list on the stack into the list of what `callee` makes of each element.
    fn compile_map(&mut self, node: NodeRef<'module>, callee: &'module Callee) {
        let list: NodeRef<'module> = node.children().next().expect("`map` has a list");
        let element_type_id: TypeId = CollectionType::list_element(&self.module.type_kind(list.type_id()));
        let empty: Value = CollectionType::empty(&self.module.type_kind(node.type_id()));
        // The results are built up below each element while the function is applied to it.
        let elements: LoopCompiler<'function> = LoopCompiler::start(
            &mut self.emitter,
            &mut self.scope,
            ElementShape::Element,
            |emitter: &mut Emitter<'_, 'function>| emitter.push_constant(empty),
        );
        self.apply(callee, element_type_id, node.position());
        self.emitter
            .call_collection(CollectionFunction::ListAppend, node.position());
        elements.finish(&mut self.emitter, &mut self.scope);
    }

    /// Appends the loop that folds the collection on the stack into the accumulated value below it.
    fn compile_fold(&mut self, node: NodeRef<'module>, callee: &'module Callee) {
        let collection: NodeRef<'module> = node.children().nth(1).expect("`fold` has a collection");
        let element_shape: ElementShape = match *self.module.type_kind(collection.type_id()) {
            TypeKind::Map(..) => ElementShape::Entry,
            _ => ElementShape::Element,
        };
        let elements: LoopCompiler<'function> = LoopCompiler::start(
            &mut self.emitter,
            &mut self.scope,
            element_shape,
            |_: &mut Emitter<'_, 'function>| {},
        );
        self.apply(callee, node.type_id(), node.position());
        elements.finish(&mut self.emitter, &mut self.scope);
    }

    /// Appends the application by a `map` or `fold`, the node at `position`, of `callee` to its arguments on top of
    /// the stack, the first of which is of the type `first_type_id`.
    fn apply(&mut self, callee: &'module Callee, first_type_id: TypeId, position: NodePosition) {
        match callee {
            Callee::Function(name) => self.emitter.call(self.callees[name]),
            Callee::Builtin(builtin) => {
                let operation: BuiltinOperation = self.builtin_operation(*builtin, first_type_id);
                self.emitter.call_builtin(operation, position);
            }
            Callee::Collection(function) => {
                self.emitter.call_collection(*function, position);
            }
        }
    }

    /// Leaves on `pending` the evaluation of a `match`, whose `children` are the scrutinee and then one body for each
    /// of the `patterns`.
    fn enter_match(
        pending: &mut Vec<Task<'module>>,
        patterns: &'module [MatchPattern],
        mut children: Vec<NodeRef<'module>>,
    ) {
        let scrutinee: NodeRef<'module> = children.remove(0);
        pending.push(Task::MatchEnd);
        for (index, (pattern, body)) in patterns.iter().zip(children).enumerate().rev() {
            let position: ArmPosition = if index + 1 == patterns.len() {
                ArmPosition::Last
            } else {
                ArmPosition::BeforeLast
            };
            pending.extend([Task::ArmEnd(position), Task::Node(body), Task::Arm(pattern)]);
        }
        pending.extend([Task::Scrutinee, Task::Node(scrutinee)]);
    }

    /// Leaves on `pending` the evaluation of `consequent` if `condition` holds, and of `alternative` if not.
    fn branch(
        pending: &mut Vec<Task<'module>>,
        condition: NodeRef<'module>,
        consequent: Task<'module>,
        alternative: Task<'module>,
    ) {
        pending.extend([
            Task::Join,
            alternative,
            Task::Alternative,
            consequent,
            Task::Condition,
            Task::Node(condition),
        ]);
    }

    /// The operation that applies `builtin`, which depends on the type of its first argument.
    fn builtin_operation(&self, builtin: Builtin, first_type_id: TypeId) -> BuiltinOperation {
        let operand_type: PrimitiveType = self
            .module
            .type_kind(first_type_id)
            .primitive_type()
            .expect("the checker only accepts primitive arguments for built-in functions");
        BuiltinOperation::of(builtin, operand_type)
            .expect("the checker only accepts types that the built-in function takes")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compiler::Compiler;
    use carbide_vm::{EmittedBuiltin, EmittedCall, OpCode, Program, StackLimit};

    impl FunctionCompiler<'_, '_, '_> {
        /// The instructions of all functions of `source`, and the functions as their callers know them.
        fn compile_all(source: &str) -> (Vec<OpCode>, Vec<FunctionIndex>) {
            let module: Module = Compiler::check(source);
            let mut builder: ProgramBuilder = ProgramBuilder::new();
            let compiled: HashMap<&FunctionName, FunctionIndex> = Compiler::compile_functions(&module, &mut builder);
            let functions: Vec<FunctionIndex> = module
                .functions()
                .iter()
                .map(|function: &FunctionDefinition| compiled[function.name()])
                .collect();
            // A program needs an entry function without parameters. An empty one adds no instructions.
            let entry: FunctionIndex =
                builder.build_function(FunctionName::new("entry").unwrap(), |function: OpenFunction<'_, '_>| {
                    function.end(FrameLayout::of_parameters(Arity::NONE), StackLimit::OF_ONE_CALL)
                });
            let program: Program = builder.finish(entry);
            (program.instructions().to_vec(), functions)
        }

        fn call_of(builtin: Builtin) -> OpCode {
            OpCode::CallBuiltin(EmittedBuiltin::of(
                BuiltinOperation::of(builtin, PrimitiveType::I32).unwrap(),
            ))
        }
    }

    #[test]
    fn test_parameters_are_the_first_locals_and_variables_come_after_them() {
        let (instructions, _): (Vec<OpCode>, Vec<FunctionIndex>) =
            FunctionCompiler::compile_all("(function f ((a Int32) (b Int32)) Int32 (let ((c (- a b))) c))");
        let first_parameter: LocalSlot = LocalSlot::FIRST;
        let second_parameter: LocalSlot = first_parameter.next();
        let variable: LocalSlot = second_parameter.next();
        assert_eq!(
            instructions,
            [
                OpCode::GetLocal(first_parameter),
                OpCode::GetLocal(second_parameter),
                FunctionCompiler::call_of(Builtin::Subtract),
                OpCode::SetLocal(variable),
                OpCode::GetLocal(variable),
                OpCode::Return,
            ]
        );
    }

    #[test]
    fn test_a_call_names_the_function_that_was_compiled_before() {
        let (instructions, functions): (Vec<OpCode>, Vec<FunctionIndex>) = FunctionCompiler::compile_all(
            "(function one ((x Int32)) Int32 x) (function two ((x Int32)) Int32 x) \
             (function both ((x Int32)) Int32 (two (one x)))",
        );
        // Each of the first two functions is a `GetLocal` and a `Return`.
        assert_eq!(
            instructions[4..],
            [
                OpCode::GetLocal(LocalSlot::FIRST),
                OpCode::CallFunction(EmittedCall::of(functions[0])),
                OpCode::CallFunction(EmittedCall::of(functions[1])),
                OpCode::Return,
            ]
        );
    }

    #[test]
    fn test_a_new_type_adds_no_instruction() {
        let (instructions, _): (Vec<OpCode>, Vec<FunctionIndex>) =
            FunctionCompiler::compile_all("(new-type Count Int32) (function f ((x Int32)) Count (Count x))");
        assert_eq!(instructions, [OpCode::GetLocal(LocalSlot::FIRST), OpCode::Return]);
    }

    #[test]
    fn test_and_is_a_branch_around_its_second_operand() {
        let (instructions, _): (Vec<OpCode>, Vec<FunctionIndex>) =
            FunctionCompiler::compile_all("(function f ((x Bool) (y Bool)) Bool (and x y))");
        assert!(matches!(
            instructions[..],
            [
                OpCode::GetLocal(_),
                OpCode::BranchIfFalse(_),
                OpCode::GetLocal(_),
                OpCode::Jump(_),
                OpCode::PushConstant(_),
                OpCode::Return,
            ]
        ));
    }
}

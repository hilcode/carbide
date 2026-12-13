use crate::emitter::{CallSite, Emitter};
use crate::host_functions::HostFunctions;
use carbide_ast::{
    BinaryOperator, Callee, FunctionDefinition, FunctionName, FunctionReference, LiteralValue, MatchPattern, NodeKind,
    NodeRef, Operator, PatternConstructor, UnaryOperator, VariableName,
};
use carbide_types::{PrimitiveType, TypeId, TypeKind, TypeRegistry};
use carbide_vm::{OpCode, Value};
use imbl::{OrdMap, OrdSet, Vector};
use std::collections::HashMap;
use std::sync::Arc;

/// The bytecode of one function, with what the program needs to know about it.
pub(crate) struct CompiledFunction {
    instructions: Vec<OpCode>,
    parameter_count: u32,
    local_count: u32,
    peak_temporaries: usize,
    call_sites: Vec<CallSite>,
}

impl CompiledFunction {
    pub(crate) fn instructions(&self) -> &[OpCode] {
        &self.instructions
    }

    pub(crate) fn parameter_count(&self) -> u32 {
        self.parameter_count
    }

    pub(crate) fn local_count(&self) -> u32 {
        self.local_count
    }

    pub(crate) fn peak_temporaries(&self) -> usize {
        self.peak_temporaries
    }

    pub(crate) fn call_sites(&self) -> &[CallSite] {
        &self.call_sites
    }
}

/// Compiles the body of one function, in one walk over its nodes.
///
/// The parameters, the variables of `let`, and the variables of patterns all live in numbered local slots. The slots
/// of a variable are free again once its scope ends.
pub(crate) struct FunctionCompiler<'a> {
    registry: &'a TypeRegistry,
    function_indexes: &'a HashMap<String, u32>,
    host_functions: &'a mut HostFunctions,
    constants: &'a mut Vec<Value>,
    emitter: Emitter,
    slots: HashMap<VariableName, u32>,
    next_slot: usize,
    slot_count: usize,
}

impl<'a> FunctionCompiler<'a> {
    pub(crate) fn compile(
        function: &'a FunctionDefinition,
        registry: &'a TypeRegistry,
        function_indexes: &'a HashMap<String, u32>,
        host_functions: &'a mut HostFunctions,
        constants: &'a mut Vec<Value>,
    ) -> CompiledFunction {
        let mut compiler: Self = Self {
            registry,
            function_indexes,
            host_functions,
            constants,
            emitter: Emitter::new(),
            slots: HashMap::new(),
            next_slot: 0,
            slot_count: 0,
        };
        for parameter in function.parameters() {
            let slot: u32 = compiler.allocate_slot();
            compiler.slots.insert(parameter.name().clone(), slot);
        }
        compiler.compile_node(function.body().root());
        compiler.emitter.emit(OpCode::Return, 1, 0);
        let (instructions, peak_temporaries, call_sites): (Vec<OpCode>, usize, Vec<CallSite>) =
            compiler.emitter.into_parts();
        CompiledFunction {
            instructions,
            parameter_count: Self::slot(function.parameters().len()),
            local_count: Self::slot(compiler.slot_count),
            peak_temporaries,
            call_sites,
        }
    }

    /// Local slots, constants, and the like are numbered by `u32`, which suffices because there is at least one node
    /// for each of them and a function body has at most `u32::MAX` nodes.
    fn slot(value: usize) -> u32 {
        u32::try_from(value).expect("a function has at most `u32::MAX` locals")
    }

    /// The number of fields or payload values of a constructor, which the checker limits to `u16::MAX`.
    fn member_count(value: usize) -> u16 {
        u16::try_from(value).expect("types have at most `u16::MAX` members")
    }

    fn allocate_slot(&mut self) -> u32 {
        let slot: u32 = Self::slot(self.next_slot);
        self.next_slot += 1;
        self.slot_count = self.slot_count.max(self.next_slot);
        slot
    }

    fn slot_of(&self, variable_name: &VariableName) -> u32 {
        *self
            .slots
            .get(variable_name)
            .unwrap_or_else(|| panic!("the checker resolves variable '{variable_name}'"))
    }

    fn compile_node(&mut self, node: NodeRef<'_>) {
        let children: Vec<NodeRef<'_>> = node.children().collect();
        match node.kind() {
            NodeKind::Literal(literal) => self.compile_literal(literal),
            NodeKind::Variable(variable_name) => {
                let slot: u32 = self.slot_of(variable_name);
                self.emitter.emit(OpCode::GetLocal(slot), 0, 1);
            }
            NodeKind::LocalLet { variable_name } => self.compile_let(variable_name, &children),
            NodeKind::IfBranch => self.compile_if(&children),
            NodeKind::Call { callee } => self.compile_call(callee, &children),
            NodeKind::ConstructStruct { .. } => {
                self.compile_children(&children);
                let count: u16 = Self::member_count(children.len());
                self.emitter.emit(OpCode::MakeStruct(count), children.len(), 1);
            }
            NodeKind::ConstructEnum { variant_index, .. } => {
                self.compile_children(&children);
                let payload_count: u16 = Self::member_count(children.len());
                let instruction: OpCode = OpCode::MakeEnum {
                    variant_index: *variant_index,
                    payload_count,
                };
                self.emitter.emit(instruction, children.len(), 1);
            }
            // A new-type is stored as the value that it wraps.
            NodeKind::ConstructNewType { .. } => self.compile_children(&children),
            NodeKind::FieldAccess { field_index } => {
                self.compile_children(&children);
                self.emitter.emit(OpCode::GetField(*field_index), 1, 1);
            }
            NodeKind::Match { patterns } => self.compile_match(patterns, &children),
            NodeKind::EmptyList => self.push_constant(Value::List(Vector::new())),
            NodeKind::EmptyMap => self.push_constant(Value::Map(OrdMap::new())),
            NodeKind::EmptySet => self.push_constant(Value::Set(OrdSet::new())),
            NodeKind::Map { function } => self.compile_map(function, &children),
            NodeKind::Fold { function } => self.compile_fold(function, &children),
        }
    }

    fn compile_children(&mut self, children: &[NodeRef<'_>]) {
        for &child in children {
            self.compile_node(child);
        }
    }

    fn compile_literal(&mut self, literal: &LiteralValue) {
        self.push_constant(Self::constant_value(literal));
    }

    fn push_constant(&mut self, value: Value) {
        let constant_index: u32 = Self::slot(self.constants.len());
        self.constants.push(value);
        self.emitter.emit(OpCode::PushConstant(constant_index), 0, 1);
    }

    fn constant_value(literal: &LiteralValue) -> Value {
        match literal {
            LiteralValue::Unit => Value::Unit,
            LiteralValue::Bool(value) => Value::Bool(*value),
            LiteralValue::I8(value) => Value::Int(i64::from(*value)),
            LiteralValue::I16(value) => Value::Int(i64::from(*value)),
            LiteralValue::I32(value) => Value::Int(i64::from(*value)),
            LiteralValue::I64(value) => Value::Int(*value),
            LiteralValue::I128(value) => Value::Int128(*value),
            LiteralValue::U8(value) => Value::UInt(u64::from(*value)),
            LiteralValue::U16(value) => Value::UInt(u64::from(*value)),
            LiteralValue::U32(value) => Value::UInt(u64::from(*value)),
            LiteralValue::U64(value) => Value::UInt(*value),
            LiteralValue::U128(value) => Value::UInt128(*value),
            LiteralValue::F32(value) => Value::Float(f64::from(*value)),
            LiteralValue::F64(value) => Value::Float(*value),
            LiteralValue::Char(value) => Value::Char(*value),
            LiteralValue::String(value) => Value::String(value.clone()),
        }
    }

    /// Children: the value, then the body.
    fn compile_let(&mut self, variable_name: &VariableName, children: &[NodeRef<'_>]) {
        let [value, body]: [NodeRef<'_>; 2] = children.try_into().expect("a `let` has a value and a body");
        self.compile_node(value);
        let first_free_slot: usize = self.next_slot;
        let slot: u32 = self.allocate_slot();
        self.emitter.emit(OpCode::SetLocal(slot), 1, 0);
        self.slots.insert(variable_name.clone(), slot);
        self.compile_node(body);
        self.slots.remove(variable_name);
        self.next_slot = first_free_slot;
    }

    /// Children: the condition, the consequent, and the alternative.
    fn compile_if(&mut self, children: &[NodeRef<'_>]) {
        let [condition, consequent, alternative]: [NodeRef<'_>; 3] =
            children.try_into().expect("an `if` has three operands");
        self.compile_node(condition);
        let depth_before: usize = self.emitter.depth() - 1;
        let skip_consequent: usize = self.emitter.emit(OpCode::BranchIfFalse(0), 1, 0);
        self.compile_node(consequent);
        let skip_alternative: usize = self.emitter.emit(OpCode::Jump(0), 0, 0);
        self.emitter.patch_jump(skip_consequent);
        self.emitter.set_depth(depth_before);
        self.compile_node(alternative);
        self.emitter.patch_jump(skip_alternative);
    }

    fn function_index(&self, function_name: &FunctionName) -> u32 {
        *self
            .function_indexes
            .get(function_name.as_str())
            .unwrap_or_else(|| panic!("the checker resolves function '{function_name}'"))
    }

    fn compile_call(&mut self, callee: &Callee, arguments: &[NodeRef<'_>]) {
        self.compile_children(arguments);
        match callee {
            Callee::Function(function_name) => {
                let function_index: u32 = self.function_index(function_name);
                self.emitter.emit_call(function_index, arguments.len());
            }
            Callee::Host(function_name) => {
                let index: u32 = self.host_functions.index_of(function_name);
                self.emitter.emit(OpCode::CallHost(index), arguments.len(), 1);
            }
            Callee::Collection(operation) => {
                let instruction: OpCode = OpCode::CallCollection {
                    operation: *operation,
                    argument_count: u32::try_from(arguments.len())
                        .expect("an operation has at most `u32::MAX` arguments"),
                };
                self.emitter.emit(instruction, arguments.len(), 1);
            }
            Callee::Operator(Operator::Unary(operator)) => {
                let instruction: OpCode = OpCode::CallUnary {
                    operator: *operator,
                    operand: Self::operand_type(operator.name(), arguments[0]),
                };
                self.emitter.emit(instruction, 1, 1);
            }
            Callee::Operator(Operator::Binary(operator)) => {
                let instruction: OpCode = OpCode::CallBinary {
                    operator: *operator,
                    operand: Self::operand_type(operator.name(), arguments[0]),
                };
                self.emitter.emit(instruction, 2, 1);
            }
        }
    }

    /// Children: the list.
    fn compile_map(&mut self, function: &FunctionReference<UnaryOperator>, children: &[NodeRef<'_>]) {
        self.compile_children(children);
        match function {
            FunctionReference::Defined(function_name) => {
                let function_index: u32 = self.function_index(function_name);
                self.emitter
                    .emit_calls(OpCode::MapFunction(function_index), function_index, 1);
            }
            FunctionReference::Host(function_name) => {
                let index: u32 = self.host_functions.index_of(function_name);
                self.emitter.emit(OpCode::MapHost(index), 1, 1);
            }
            FunctionReference::Operator(operator) => {
                let list_kind: Arc<TypeKind> = self.kind_of(children[0]);
                let TypeKind::List(element_type_id) = &*list_kind else {
                    panic!("the checker only maps over lists");
                };
                let instruction: OpCode = OpCode::MapOperator {
                    operator: *operator,
                    operand: Self::primitive(operator.name(), *element_type_id),
                };
                self.emitter.emit(instruction, 1, 1);
            }
        }
    }

    /// Children: the initial value, then the collection.
    fn compile_fold(&mut self, function: &FunctionReference<BinaryOperator>, children: &[NodeRef<'_>]) {
        self.compile_children(children);
        match function {
            FunctionReference::Defined(function_name) => {
                let function_index: u32 = self.function_index(function_name);
                self.emitter
                    .emit_calls(OpCode::FoldFunction(function_index), function_index, 2);
            }
            FunctionReference::Host(function_name) => {
                let index: u32 = self.host_functions.index_of(function_name);
                self.emitter.emit(OpCode::FoldHost(index), 2, 1);
            }
            FunctionReference::Operator(operator) => {
                let instruction: OpCode = OpCode::FoldOperator {
                    operator: *operator,
                    operand: Self::operand_type(operator.name(), children[0]),
                };
                self.emitter.emit(instruction, 2, 1);
            }
        }
    }

    fn kind_of(&self, node: NodeRef<'_>) -> Arc<TypeKind> {
        self.registry
            .get_kind(node.type_id())
            .expect("the types of a checked body are registered")
    }

    fn primitive(operator_name: &str, type_id: TypeId) -> PrimitiveType {
        PrimitiveType::from_type_id(type_id)
            .unwrap_or_else(|| panic!("the checker only accepts primitive arguments for `{operator_name}`"))
    }

    /// The type of the first argument of an operator, which determines what the operator does.
    fn operand_type(operator_name: &str, first_argument: NodeRef<'_>) -> PrimitiveType {
        Self::primitive(operator_name, first_argument.type_id())
    }

    /// Children: the scrutinee, then one body per pattern.
    ///
    /// The arms are tried in order. An arm that does not match jumps to the next one; the checker proves that the last
    /// arm cannot fail to match when every earlier arm did.
    fn compile_match(&mut self, patterns: &[MatchPattern], children: &[NodeRef<'_>]) {
        let (&scrutinee, bodies): (&NodeRef<'_>, &[NodeRef<'_>]) =
            children.split_first().expect("a `match` has a scrutinee");
        let depth_before: usize = self.emitter.depth();
        let first_free_slot: usize = self.next_slot;
        self.compile_node(scrutinee);
        let scrutinee_slot: u32 = self.allocate_slot();
        self.emitter.emit(OpCode::SetLocal(scrutinee_slot), 1, 0);
        let mut jumps_to_end: Vec<usize> = Vec::new();
        for (index, (pattern, &body)) in patterns.iter().zip(bodies).enumerate() {
            let arm_first_free_slot: usize = self.next_slot;
            let mut failure_jumps: Vec<usize> = Vec::new();
            self.compile_pattern(pattern, scrutinee_slot, &mut failure_jumps);
            self.compile_node(body);
            self.forget_pattern_variables(pattern);
            self.next_slot = arm_first_free_slot;
            let is_last: bool = index + 1 == patterns.len();
            if is_last && failure_jumps.is_empty() {
                break;
            }
            jumps_to_end.push(self.emitter.emit(OpCode::Jump(0), 0, 0));
            for failure_jump in failure_jumps {
                self.emitter.patch_jump(failure_jump);
            }
            self.emitter.set_depth(depth_before);
            if is_last {
                self.emitter.emit(OpCode::Unreachable, 0, 0);
            }
        }
        for jump_to_end in jumps_to_end {
            self.emitter.patch_jump(jump_to_end);
        }
        self.emitter.set_depth(depth_before + 1);
        self.next_slot = first_free_slot;
    }

    /// Emits the tests that check that the value in `slot` matches `pattern` and the extraction of its parts into
    /// slots. A variable of the pattern names the slot of the part that it matches, so it costs nothing.
    fn compile_pattern(&mut self, pattern: &MatchPattern, slot: u32, failure_jumps: &mut Vec<usize>) {
        let (constructor, fields): (&PatternConstructor, &[MatchPattern]) = match pattern {
            MatchPattern::Binding { variable_name, .. } => {
                self.slots.insert(variable_name.clone(), slot);
                return;
            }
            MatchPattern::Constructor { constructor, fields } => (constructor, fields),
        };
        match constructor {
            // A new-type is stored as the value that it wraps.
            PatternConstructor::NewType { .. } => self.compile_pattern(&fields[0], slot, failure_jumps),
            PatternConstructor::Struct { .. } => self.compile_field_patterns(fields, slot, failure_jumps),
            PatternConstructor::Variant { variant_index, .. } => {
                self.emitter.emit(OpCode::GetLocal(slot), 0, 1);
                let instruction: OpCode = OpCode::JumpUnlessVariant {
                    variant_index: *variant_index,
                    offset: 0,
                };
                failure_jumps.push(self.emitter.emit(instruction, 1, 0));
                self.compile_field_patterns(fields, slot, failure_jumps)
            }
        }
    }

    fn compile_field_patterns(&mut self, fields: &[MatchPattern], slot: u32, failure_jumps: &mut Vec<usize>) {
        for (field_index, field) in fields.iter().enumerate() {
            let field_slot: u32 = self.allocate_slot();
            let field_index: u16 = Self::member_count(field_index);
            self.emitter.emit(OpCode::GetLocal(slot), 0, 1);
            self.emitter.emit(OpCode::GetField(field_index), 1, 1);
            self.emitter.emit(OpCode::SetLocal(field_slot), 1, 0);
            self.compile_pattern(field, field_slot, failure_jumps);
        }
    }

    fn forget_pattern_variables(&mut self, pattern: &MatchPattern) {
        match pattern {
            MatchPattern::Binding { variable_name, .. } => {
                self.slots.remove(variable_name);
            }
            MatchPattern::Constructor { fields, .. } => {
                for field in fields {
                    self.forget_pattern_variables(field);
                }
            }
        }
    }
}

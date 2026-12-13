use crate::host_type::HostType;
use crate::opcode::OpCode;
use crate::value::Value;
use smol_str::SmolStr;

/// Where a function starts and how large its frame is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FunctionEntry {
    first_instruction: u32,
    parameter_count: u32,
    local_count: u32,
}

impl FunctionEntry {
    /// `local_count` includes the parameters, which are the first locals.
    #[must_use]
    pub fn new(first_instruction: u32, parameter_count: u32, local_count: u32) -> Self {
        assert!(parameter_count <= local_count, "parameters are locals");
        Self {
            first_instruction,
            parameter_count,
            local_count,
        }
    }

    #[must_use]
    pub fn first_instruction(&self) -> usize {
        self.first_instruction as usize
    }

    #[must_use]
    pub fn parameter_count(&self) -> usize {
        self.parameter_count as usize
    }

    #[must_use]
    pub fn local_count(&self) -> usize {
        self.local_count as usize
    }
}

/// What a program and a host agree on about a host function: the types of the arguments and of the result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostSignature {
    parameter_types: Vec<HostType>,
    return_type: HostType,
}

impl HostSignature {
    #[must_use]
    pub fn new(parameter_types: Vec<HostType>, return_type: HostType) -> Self {
        Self {
            parameter_types,
            return_type,
        }
    }

    #[must_use]
    pub fn parameter_types(&self) -> &[HostType] {
        &self.parameter_types
    }

    #[must_use]
    pub fn parameter_count(&self) -> usize {
        self.parameter_types.len()
    }

    #[must_use]
    pub fn return_type(&self) -> HostType {
        self.return_type
    }
}

/// A host function that a program calls: the name that the host registers it under, and the signature that the
/// program declares for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostFunctionEntry {
    name: SmolStr,
    signature: HostSignature,
}

impl HostFunctionEntry {
    #[must_use]
    pub fn new(name: SmolStr, signature: HostSignature) -> Self {
        Self { name, signature }
    }

    #[must_use]
    pub fn name(&self) -> &SmolStr {
        &self.name
    }

    #[must_use]
    pub fn signature(&self) -> &HostSignature {
        &self.signature
    }

    #[must_use]
    pub fn parameter_count(&self) -> usize {
        self.signature.parameter_count()
    }
}

/// Linear bytecode, ready to run.
///
/// The compiler computes how large the operand stack (which also holds the locals of every active call) and the
/// call stack can get, so that the VM can allocate them up front.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    instructions: Vec<OpCode>,
    constants: Vec<Value>,
    functions: Vec<FunctionEntry>,
    host_functions: Vec<HostFunctionEntry>,
    entry_function_index: u32,
    max_stack_size: usize,
    max_call_depth: usize,
}

impl Program {
    #[must_use]
    pub fn new(
        instructions: Vec<OpCode>,
        constants: Vec<Value>,
        functions: Vec<FunctionEntry>,
        entry_function_index: u32,
        max_stack_size: usize,
        max_call_depth: usize,
    ) -> Self {
        assert!(
            (entry_function_index as usize) < functions.len(),
            "the entry function is one of the functions"
        );
        Self {
            instructions,
            constants,
            functions,
            host_functions: Vec::new(),
            entry_function_index,
            max_stack_size,
            max_call_depth,
        }
    }

    /// Declares the host functions that `OpCode::CallHost` indexes into. A program without any needs no call.
    #[must_use]
    pub fn with_host_functions(mut self, host_functions: Vec<HostFunctionEntry>) -> Self {
        self.host_functions = host_functions;
        self
    }

    #[must_use]
    pub fn instructions(&self) -> &[OpCode] {
        &self.instructions
    }

    #[must_use]
    pub fn constants(&self) -> &[Value] {
        &self.constants
    }

    #[must_use]
    pub fn functions(&self) -> &[FunctionEntry] {
        &self.functions
    }

    /// The host functions that the program calls, in the order of their `CallHost` indexes.
    #[must_use]
    pub fn host_functions(&self) -> &[HostFunctionEntry] {
        &self.host_functions
    }

    /// The function that running the program calls.
    #[must_use]
    pub fn entry_function(&self) -> &FunctionEntry {
        &self.functions[self.entry_function_index as usize]
    }

    /// The most values that the operand stack holds at any time.
    #[must_use]
    pub fn max_stack_size(&self) -> usize {
        self.max_stack_size
    }

    /// The most calls that are active at any time, the entry function's included.
    #[must_use]
    pub fn max_call_depth(&self) -> usize {
        self.max_call_depth
    }
}

#[cfg(test)]
mod tests {
    use super::{FunctionEntry, HostFunctionEntry, HostSignature, Program};
    use crate::host_type::HostType;
    use crate::opcode::OpCode;
    use crate::value::Value;
    use smol_str::SmolStr;

    #[test]
    fn test_function_entry_accessors() {
        let entry: FunctionEntry = FunctionEntry::new(7, 2, 5);
        assert_eq!(entry.first_instruction(), 7);
        assert_eq!(entry.parameter_count(), 2);
        assert_eq!(entry.local_count(), 5);
    }

    #[test]
    #[should_panic(expected = "parameters are locals")]
    fn test_function_entry_with_more_parameters_than_locals_panics() {
        let _ = FunctionEntry::new(0, 3, 2);
    }

    #[test]
    fn test_program_accessors() {
        let functions: Vec<FunctionEntry> = vec![FunctionEntry::new(0, 1, 1), FunctionEntry::new(1, 0, 0)];
        let program: Program = Program::new(
            vec![OpCode::Return, OpCode::PushConstant(0)],
            vec![Value::Unit],
            functions.clone(),
            1,
            4,
            2,
        );
        assert_eq!(program.instructions().len(), 2);
        assert_eq!(program.constants(), &[Value::Unit]);
        assert_eq!(program.functions(), functions.as_slice());
        assert_eq!(program.entry_function(), &functions[1]);
        assert_eq!(program.max_stack_size(), 4);
        assert_eq!(program.max_call_depth(), 2);
    }

    #[test]
    fn test_host_functions() {
        let program: Program = Program::new(Vec::new(), Vec::new(), vec![FunctionEntry::new(0, 0, 0)], 0, 0, 1);
        assert!(program.host_functions().is_empty());
        let signature: HostSignature = HostSignature::new(vec![HostType::Float64, HostType::Int32], HostType::Bool);
        assert_eq!(signature.parameter_types(), &[HostType::Float64, HostType::Int32]);
        assert_eq!(signature.parameter_count(), 2);
        assert_eq!(signature.return_type(), HostType::Bool);
        let entry: HostFunctionEntry = HostFunctionEntry::new(SmolStr::new("distance"), signature.clone());
        assert_eq!(entry.name(), "distance");
        assert_eq!(entry.signature(), &signature);
        assert_eq!(entry.parameter_count(), 2);
        let program: Program = program.with_host_functions(vec![entry.clone()]);
        assert_eq!(program.host_functions(), &[entry]);
    }

    #[test]
    #[should_panic(expected = "the entry function is one of the functions")]
    fn test_program_without_its_entry_function_panics() {
        let _ = Program::new(Vec::new(), Vec::new(), Vec::new(), 0, 0, 0);
    }
}

use crate::error::VmError;
use crate::host_type::HostType;
use crate::program::{HostFunctionEntry, HostSignature, Program};
use crate::value::Value;
use crate::value_kind::ValueKind;
use smol_str::SmolStr;
use std::any::Any;
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use thiserror::Error;

/// Why a host function could not produce a result. The program stops with `VmError::HostFailure`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{message}")]
pub struct HostError {
    message: SmolStr,
}

impl HostError {
    #[must_use]
    pub fn new(message: impl Into<SmolStr>) -> Self {
        Self {
            message: message.into(),
        }
    }

    #[must_use]
    pub fn message(&self) -> &str {
        self.message.as_str()
    }
}

/// Why a host function could not be registered.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HostRegistryError {
    #[error("Host function `{0}` is already registered")]
    AlreadyRegistered(SmolStr),
}

/// A native function that a program can call. It reads the host's `Context` and nothing else of the host, which is
/// what lets many VMs share one context across threads; that it is also deterministic is up to the host, because
/// nothing stops a function from consulting a clock or from keeping state of its own. It must return a value of the
/// kind that its signature states, which the VM checks after every call.
pub type HostFunction<Context> = Box<dyn Fn(&Context, &[Value]) -> Result<Value, HostError> + Send + Sync>;

struct RegisteredHostFunction<Context> {
    signature: HostSignature,
    function: HostFunction<Context>,
}

/// The native functions that the host offers to programs, by the name that programs declare them with. Every
/// program can call every function of the registry.
pub struct HostRegistry<Context> {
    functions: HashMap<SmolStr, RegisteredHostFunction<Context>>,
}

impl<Context> Default for HostRegistry<Context> {
    fn default() -> Self {
        Self {
            functions: HashMap::new(),
        }
    }
}

impl<Context> HostRegistry<Context> {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes `function` callable by programs that declare a host function called `name` with the types of arguments
    /// and of result that `signature` states.
    pub fn register(
        &mut self,
        name: impl Into<SmolStr>,
        signature: HostSignature,
        function: impl Fn(&Context, &[Value]) -> Result<Value, HostError> + Send + Sync + 'static,
    ) -> Result<(), HostRegistryError> {
        match self.functions.entry(name.into()) {
            Entry::Occupied(occupied) => Err(HostRegistryError::AlreadyRegistered(occupied.key().clone())),
            Entry::Vacant(vacant) => {
                vacant.insert(RegisteredHostFunction {
                    signature,
                    function: Box::new(function),
                });
                Ok(())
            }
        }
    }

    /// Finds the function for every host function that `program` calls, so that a missing one, or one whose
    /// signature is not the one that the program declares, is reported before the program starts rather than in the
    /// middle of a run. The result can only run `program`.
    pub fn bind<'run>(&'run self, program: &'run Program) -> Result<BoundProgram<'run, Context>, VmError> {
        let functions: Vec<BoundHostFunction<'run, Context>> = program
            .host_functions()
            .iter()
            .map(|entry: &HostFunctionEntry| self.bind_entry(entry))
            .collect::<Result<_, _>>()?;
        Ok(BoundProgram { program, functions })
    }

    fn bind_entry(&self, entry: &HostFunctionEntry) -> Result<BoundHostFunction<'_, Context>, VmError> {
        let registered: &RegisteredHostFunction<Context> = self
            .functions
            .get(entry.name())
            .ok_or_else(|| VmError::UnboundHostFunction(entry.name().clone()))?;
        if registered.signature != *entry.signature() {
            return Err(VmError::HostSignatureMismatch(entry.name().clone()));
        }
        Ok(BoundHostFunction {
            name: entry.name().clone(),
            parameter_count: entry.parameter_count(),
            return_type: entry.signature().return_type(),
            function: &registered.function,
        })
    }
}

struct BoundHostFunction<'registry, Context> {
    name: SmolStr,
    parameter_count: usize,
    return_type: HostType,
    function: &'registry HostFunction<Context>,
}

/// A program together with the host functions that it calls, in the order of its `CallHost` indexes. Only
/// `HostRegistry::bind` makes one, so the functions always belong to the program.
pub struct BoundProgram<'run, Context> {
    program: &'run Program,
    functions: Vec<BoundHostFunction<'run, Context>>,
}

impl<'run, Context> BoundProgram<'run, Context> {
    #[must_use]
    pub fn program(&self) -> &'run Program {
        self.program
    }

    /// The number of arguments that the function with this index takes.
    pub(crate) fn parameter_count(&self, index: usize) -> usize {
        self.functions[index].parameter_count
    }

    /// Pairs the functions with the context that they read, which is all that a run needs to call them.
    pub(crate) fn with_context<'call>(
        &'call self,
        context: &'call Context,
    ) -> ContextualHostFunctions<'call, 'run, Context> {
        ContextualHostFunctions { bound: self, context }
    }

    /// Calls a host function and checks that its result is of the type that its signature states.
    ///
    /// A panic inside the function is caught here, so that it never unwinds into the VM or its caller. That works
    /// only while panics unwind: with `panic = "abort"` the process ends, and the panic hook still reports the panic
    /// before it is turned into a `VmError::HostPanic`.
    fn call(&self, index: usize, context: &Context, arguments: &[Value]) -> Result<Value, VmError> {
        let bound: &BoundHostFunction<'_, Context> = &self.functions[index];
        // The function only gets shared references to the context and to values that it cannot change, and the VM
        // discards its stacks when the run fails, so a panic cannot leave anything inconsistent that the VM reuses.
        match catch_unwind(AssertUnwindSafe(|| (bound.function)(context, arguments))) {
            Ok(Ok(value)) => Self::checked(bound, value),
            Ok(Err(error)) => Err(VmError::HostFailure {
                function: bound.name.clone(),
                message: SmolStr::new(error.message()),
            }),
            Err(payload) => Err(VmError::HostPanic {
                function: bound.name.clone(),
                message: Self::panic_message(payload.as_ref()),
            }),
        }
    }

    fn checked(bound: &BoundHostFunction<'_, Context>, value: Value) -> Result<Value, VmError> {
        if bound.return_type.accepts(&value) {
            Ok(value)
        } else {
            Err(VmError::HostResultMismatch {
                function: bound.name.clone(),
                expected: bound.return_type,
                found: ValueKind::of(&value),
            })
        }
    }

    fn panic_message(payload: &(dyn Any + Send)) -> SmolStr {
        if let Some(message) = payload.downcast_ref::<&str>() {
            SmolStr::new(message)
        } else if let Some(message) = payload.downcast_ref::<String>() {
            SmolStr::new(message)
        } else {
            SmolStr::new("no message")
        }
    }
}

/// How a run calls host functions without knowing the type of the host's context, so that the interpreter loop is
/// compiled once rather than once per context type.
pub(crate) trait HostCalls {
    fn parameter_count(&self, index: usize) -> usize;

    fn call(&self, index: usize, arguments: &[Value]) -> Result<Value, VmError>;
}

/// The host functions of a program together with the context that they read.
pub(crate) struct ContextualHostFunctions<'call, 'run, Context> {
    bound: &'call BoundProgram<'run, Context>,
    context: &'call Context,
}

impl<Context> HostCalls for ContextualHostFunctions<'_, '_, Context> {
    fn parameter_count(&self, index: usize) -> usize {
        self.bound.parameter_count(index)
    }

    fn call(&self, index: usize, arguments: &[Value]) -> Result<Value, VmError> {
        self.bound.call(index, self.context, arguments)
    }
}

#[cfg(test)]
mod tests {
    use super::{BoundProgram, HostCalls, HostError, HostRegistry, HostRegistryError};
    use crate::error::VmError;
    use crate::host_type::HostType;
    use crate::opcode::OpCode;
    use crate::program::{FunctionEntry, HostFunctionEntry, HostSignature, Program};
    use crate::value::Value;
    use crate::value_kind::ValueKind;
    use smol_str::SmolStr;
    use std::panic::panic_any;
    use std::rc::Rc;
    use std::thread::{scope, ScopedJoinHandle};

    fn signature(parameter_count: usize, return_type: HostType) -> HostSignature {
        HostSignature::new(vec![HostType::Int64; parameter_count], return_type)
    }

    /// A program whose host functions take one integer each and return `return_type`.
    fn program_calling(names: &[&str], return_type: HostType) -> Program {
        let entries: Vec<HostFunctionEntry> = names
            .iter()
            .map(|name: &&str| HostFunctionEntry::new(SmolStr::new(name), signature(1, return_type)))
            .collect();
        Program::new(
            vec![OpCode::Return],
            Vec::new(),
            vec![FunctionEntry::new(0, 0, 0)],
            0,
            1,
            1,
        )
        .with_host_functions(entries)
    }

    fn unit_host(_: &(), _: &[Value]) -> Result<Value, HostError> {
        Ok(Value::Unit)
    }

    fn double_it() -> HostRegistry<i64> {
        let mut registry: HostRegistry<i64> = HostRegistry::new();
        registry
            .register(
                "double",
                signature(1, HostType::Int64),
                |context: &i64, arguments: &[Value]| match arguments {
                    [Value::Int(value)] => Ok(Value::Int(value * 2 + context)),
                    _ => Err(HostError::new("expected one integer")),
                },
            )
            .unwrap();
        registry
    }

    #[test]
    fn test_a_registry_is_send_and_sync_whatever_its_context() {
        fn assert_send_and_sync<T: Send + Sync>() {}
        assert_send_and_sync::<HostRegistry<Rc<()>>>();
    }

    #[test]
    fn test_threads_share_a_registry_and_a_context() {
        let registry: HostRegistry<i64> = double_it();
        let program: Program = program_calling(&["double"], HostType::Int64);
        let context: i64 = 1;
        let shared: (&HostRegistry<i64>, &Program, &i64) = (&registry, &program, &context);
        let results: Vec<Value> = scope(|threads| {
            let handles: Vec<ScopedJoinHandle<'_, Value>> = (0..4_i64)
                .map(|number: i64| {
                    threads.spawn(move || {
                        let bound: BoundProgram<'_, i64> = shared.0.bind(shared.1).unwrap();
                        bound.call(0, shared.2, &[Value::Int(number)]).unwrap()
                    })
                })
                .collect();
            handles
                .into_iter()
                .map(|handle: ScopedJoinHandle<'_, Value>| handle.join().unwrap())
                .collect()
        });
        let expected: Vec<Value> = (0..4_i64).map(|number: i64| Value::Int(number * 2 + 1)).collect();
        assert_eq!(results, expected);
    }

    #[test]
    fn test_host_error() {
        let error: HostError = HostError::new("no navmesh");
        assert_eq!(error.message(), "no navmesh");
        assert_eq!(error.to_string(), "no navmesh");
    }

    #[test]
    fn test_registering_zero_one_and_many_functions() {
        let program: Program = program_calling(&["a", "b"], HostType::Unit);
        let mut registry: HostRegistry<()> = HostRegistry::new();
        assert_eq!(
            registry.bind(&program).err(),
            Some(VmError::UnboundHostFunction(SmolStr::new("a")))
        );
        registry.register("a", signature(1, HostType::Unit), unit_host).unwrap();
        assert_eq!(
            registry.bind(&program).err(),
            Some(VmError::UnboundHostFunction(SmolStr::new("b")))
        );
        registry.register("b", signature(1, HostType::Unit), unit_host).unwrap();
        let bound: BoundProgram<'_, ()> = registry.bind(&program).unwrap();
        assert_eq!(bound.call(0, &(), &[]), Ok(Value::Unit));
        assert_eq!(bound.call(1, &(), &[]), Ok(Value::Unit));
    }

    #[test]
    fn test_registering_a_name_twice_fails() {
        let mut registry: HostRegistry<()> = HostRegistry::new();
        registry.register("a", signature(0, HostType::Unit), unit_host).unwrap();
        assert_eq!(
            registry.register("a", signature(0, HostType::Unit), unit_host),
            Err(HostRegistryError::AlreadyRegistered(SmolStr::new("a")))
        );
    }

    #[test]
    fn test_binding_zero_one_and_many_functions() {
        let registry: HostRegistry<i64> = double_it();
        let none_program: Program = program_calling(&[], HostType::Int64);
        let none: BoundProgram<'_, i64> = registry.bind(&none_program).unwrap();
        assert_eq!(none.functions.len(), 0);
        let one_program: Program = program_calling(&["double"], HostType::Int64);
        let one: BoundProgram<'_, i64> = registry.bind(&one_program).unwrap();
        assert_eq!(one.functions.len(), 1);
        assert_eq!(one.parameter_count(0), 1);
        let many_program: Program = program_calling(&["double", "double"], HostType::Int64);
        let many: BoundProgram<'_, i64> = registry.bind(&many_program).unwrap();
        assert_eq!(many.functions.len(), 2);
        assert_eq!(many.program().host_functions().len(), 2);
    }

    #[test]
    fn test_binding_reports_the_first_missing_function() {
        let registry: HostRegistry<i64> = double_it();
        let program: Program = program_calling(&["double", "missing", "other"], HostType::Int64);
        assert_eq!(
            registry.bind(&program).err(),
            Some(VmError::UnboundHostFunction(SmolStr::new("missing")))
        );
    }

    #[test]
    fn test_binding_refuses_a_function_with_another_signature() {
        let registry: HostRegistry<i64> = double_it();
        let mismatch: VmError = VmError::HostSignatureMismatch(SmolStr::new("double"));
        let more_parameters: Program = Program::new(
            vec![OpCode::Return],
            Vec::new(),
            vec![FunctionEntry::new(0, 0, 0)],
            0,
            1,
            1,
        )
        .with_host_functions(vec![HostFunctionEntry::new(
            SmolStr::new("double"),
            signature(2, HostType::Int64),
        )]);
        assert_eq!(registry.bind(&more_parameters).err(), Some(mismatch.clone()));
        let fewer_parameters: Program = Program::new(
            vec![OpCode::Return],
            Vec::new(),
            vec![FunctionEntry::new(0, 0, 0)],
            0,
            1,
            1,
        )
        .with_host_functions(vec![HostFunctionEntry::new(
            SmolStr::new("double"),
            signature(0, HostType::Int64),
        )]);
        assert_eq!(registry.bind(&fewer_parameters).err(), Some(mismatch.clone()));
        assert_eq!(
            registry.bind(&program_calling(&["double"], HostType::Float64)).err(),
            Some(mismatch.clone())
        );
        let other_kind: Program = Program::new(
            vec![OpCode::Return],
            Vec::new(),
            vec![FunctionEntry::new(0, 0, 0)],
            0,
            1,
            1,
        )
        .with_host_functions(vec![HostFunctionEntry::new(
            SmolStr::new("double"),
            HostSignature::new(vec![HostType::Float64], HostType::Int64),
        )]);
        assert_eq!(registry.bind(&other_kind).err(), Some(mismatch));
    }

    #[test]
    fn test_calls_through_the_context_trait() {
        let registry: HostRegistry<i64> = double_it();
        let program: Program = program_calling(&["double"], HostType::Int64);
        let bound: BoundProgram<'_, i64> = registry.bind(&program).unwrap();
        let hosts: Box<dyn HostCalls + '_> = Box::new(bound.with_context(&1));
        assert_eq!(hosts.parameter_count(0), 1);
        assert_eq!(hosts.call(0, &[Value::Int(4)]), Ok(Value::Int(9)));
    }

    #[test]
    fn test_calling_returns_the_value() {
        let registry: HostRegistry<i64> = double_it();
        let program: Program = program_calling(&["double"], HostType::Int64);
        let bound: BoundProgram<'_, i64> = registry.bind(&program).unwrap();
        assert_eq!(bound.call(0, &1, &[Value::Int(20)]), Ok(Value::Int(41)));
    }

    #[test]
    fn test_calling_reports_a_failure_of_the_function() {
        let registry: HostRegistry<i64> = double_it();
        let program: Program = program_calling(&["double"], HostType::Int64);
        let bound: BoundProgram<'_, i64> = registry.bind(&program).unwrap();
        assert_eq!(
            bound.call(0, &1, &[]),
            Err(VmError::HostFailure {
                function: SmolStr::new("double"),
                message: SmolStr::new("expected one integer"),
            })
        );
    }

    #[test]
    fn test_calling_refuses_a_result_of_another_kind() {
        let mut registry: HostRegistry<()> = HostRegistry::new();
        registry
            .register("liar", signature(1, HostType::Float64), |_: &(), _: &[Value]| {
                Ok(Value::Int(1))
            })
            .unwrap();
        let program: Program = program_calling(&["liar"], HostType::Float64);
        let bound: BoundProgram<'_, ()> = registry.bind(&program).unwrap();
        assert_eq!(
            bound.call(0, &(), &[Value::Int(0)]),
            Err(VmError::HostResultMismatch {
                function: SmolStr::new("liar"),
                expected: HostType::Float64,
                found: ValueKind::Int,
            })
        );
    }

    #[test]
    fn test_calling_refuses_a_number_out_of_the_range_of_its_type() {
        let mut registry: HostRegistry<()> = HostRegistry::new();
        registry
            .register(
                "narrow",
                signature(1, HostType::Int32),
                |_: &(), arguments: &[Value]| Ok(arguments[0].clone()),
            )
            .unwrap();
        let program: Program = program_calling(&["narrow"], HostType::Int32);
        let bound: BoundProgram<'_, ()> = registry.bind(&program).unwrap();
        assert_eq!(
            bound.call(0, &(), &[Value::Int(i64::from(i32::MAX))]),
            Ok(Value::Int(i64::from(i32::MAX)))
        );
        assert_eq!(
            bound.call(0, &(), &[Value::Int(i64::from(i32::MAX) + 1)]),
            Err(VmError::HostResultMismatch {
                function: SmolStr::new("narrow"),
                expected: HostType::Int32,
                found: ValueKind::Int,
            })
        );
    }

    #[test]
    fn test_binding_refuses_another_width_of_the_same_kind() {
        let mut registry: HostRegistry<()> = HostRegistry::new();
        registry
            .register("wide", signature(1, HostType::Int64), |_: &(), _: &[Value]| {
                Ok(Value::Int(0))
            })
            .unwrap();
        assert_eq!(
            registry.bind(&program_calling(&["wide"], HostType::Int32)).err(),
            Some(VmError::HostSignatureMismatch(SmolStr::new("wide")))
        );
        let program: Program = program_calling(&["wide"], HostType::Int64);
        let bound: BoundProgram<'_, ()> = registry.bind(&program).unwrap();
        assert_eq!(bound.call(0, &(), &[Value::Int(1)]), Ok(Value::Int(0)));
    }

    #[test]
    fn test_calling_catches_panics_of_each_kind_of_payload() {
        let mut registry: HostRegistry<()> = HostRegistry::new();
        let unit: HostSignature = signature(1, HostType::Unit);
        registry
            .register("literal", unit.clone(), |_: &(), _: &[Value]| panic!("boom"))
            .unwrap();
        registry
            .register("formatted", unit.clone(), |_: &(), arguments: &[Value]| {
                panic!("bad {}", arguments.len())
            })
            .unwrap();
        registry
            .register("opaque", unit, |_: &(), _: &[Value]| panic_any(42_u8))
            .unwrap();
        let program: Program = program_calling(&["literal", "formatted", "opaque"], HostType::Unit);
        let bound: BoundProgram<'_, ()> = registry.bind(&program).unwrap();
        let panicked: fn(&str, &str) -> VmError = |function: &str, message: &str| VmError::HostPanic {
            function: SmolStr::new(function),
            message: SmolStr::new(message),
        };
        assert_eq!(bound.call(0, &(), &[]), Err(panicked("literal", "boom")));
        assert_eq!(bound.call(1, &(), &[Value::Unit]), Err(panicked("formatted", "bad 1")));
        assert_eq!(bound.call(2, &(), &[]), Err(panicked("opaque", "no message")));
    }
}

use carbide_ast::{
    AstBuffer, AstBuilder, ChildCount, FunctionDefinition, HostFunctionDefinition, LiteralValue, Module, NodeRef,
    NodeSpec, ParameterDefinition,
};
use carbide_compiler::Compiler;
use carbide_types::{
    EnumDef, FieldDef, NewTypeDef, StructDef, TypeId, TypeKind, TypeRegistry, VariantDef, VariantIndex,
};
use carbide_vm::{
    CarbideVm, Gas, HostError, HostRegistry, HostSignature, HostType, Program, Value, ValueKind, VmError,
};

/// Runs candidate bodies the way a fitness evaluation would: by compiling a module and running it in the VM.
pub(crate) struct Candidates;

impl Candidates {
    /// A buffer of `nodes`, which come children first.
    pub(crate) fn tree(nodes: Vec<NodeSpec>) -> AstBuffer {
        let mut builder: AstBuilder = AstBuilder::new();
        for node in nodes {
            builder.push(node);
        }
        builder.finish().unwrap()
    }

    /// The node at `position` in the order that the buffer lists its nodes, children first.
    pub(crate) fn node(buffer: &AstBuffer, position: usize) -> NodeRef<'_> {
        buffer
            .node_refs()
            .nth(position)
            .expect("the buffer has a node at the position")
    }

    /// A buffer of one node.
    pub(crate) fn single(node: NodeSpec) -> AstBuffer {
        Self::tree(vec![node])
    }

    /// A value of every type that a test uses as a parameter.
    pub(crate) fn sample_value(type_id: TypeId) -> LiteralValue {
        match type_id {
            TypeId::BOOL => LiteralValue::Bool(true),
            TypeId::F64 => LiteralValue::F64(1.5),
            TypeId::I32 => LiteralValue::I32(3),
            other => LiteralValue::zero(other).expect("a type that tests use has a sample value"),
        }
    }

    /// A function `main` without parameters whose body binds each parameter to its value with a `let` and then
    /// evaluates the candidate.
    pub(crate) fn module(body: &AstBuffer, parameters: &[ParameterDefinition], values: &[LiteralValue]) -> Module {
        Self::module_in(TypeRegistry::new(), Vec::new(), body, parameters, Some(values))
    }

    /// Like `module`, in a module with the types of `registry`. Without `values`, each parameter is bound to a
    /// value built from the registry's definition of its type.
    pub(crate) fn module_in(
        registry: TypeRegistry,
        defined_type_ids: Vec<TypeId>,
        body: &AstBuffer,
        parameters: &[ParameterDefinition],
        values: Option<&[LiteralValue]>,
    ) -> Module {
        Self::module_with_functions(
            registry,
            defined_type_ids,
            body,
            parameters,
            values,
            Vec::new(),
            Vec::new(),
        )
    }

    /// Like `module_in`, with more functions, and host functions, that the candidate may call.
    pub(crate) fn module_with_functions(
        registry: TypeRegistry,
        defined_type_ids: Vec<TypeId>,
        body: &AstBuffer,
        parameters: &[ParameterDefinition],
        values: Option<&[LiteralValue]>,
        mut functions: Vec<FunctionDefinition>,
        host_functions: Vec<HostFunctionDefinition>,
    ) -> Module {
        let mut buffer: AstBuffer = body.clone();
        let return_type: TypeId = buffer.root().type_id();
        for (index, parameter) in parameters.iter().enumerate() {
            let mut builder: AstBuilder = AstBuilder::new();
            match values {
                Some(values) => {
                    builder.push(NodeSpec::literal(values[index].clone()));
                }
                None => Self::push_sample(&registry, parameter.type_id(), &mut builder),
            }
            builder
                .push(NodeSpec::variable("placeholder", return_type))
                .push(NodeSpec::local_let(parameter.name().clone(), return_type));
            let wrapper: AstBuffer = builder.finish().unwrap();
            let placeholder: NodeRef<'_> = wrapper.root().children().nth(1).unwrap();
            buffer = wrapper.with_subtree_replaced(placeholder, &buffer).unwrap();
        }
        let main: FunctionDefinition = FunctionDefinition::new("main", Vec::new(), return_type, buffer);
        functions.push(main);
        Module::new(registry, defined_type_ids, functions).with_host_functions(host_functions)
    }

    /// Runs the candidate in a module with these functions, and with the host function `halve`, which halves a
    /// `Float64`, registered. The candidate has to give a float.
    pub(crate) fn assert_runs_with_functions(
        body: &AstBuffer,
        parameters: &[ParameterDefinition],
        functions: Vec<FunctionDefinition>,
        host_functions: Vec<HostFunctionDefinition>,
    ) {
        let values: Vec<LiteralValue> = parameters
            .iter()
            .map(|parameter: &ParameterDefinition| Self::sample_value(parameter.type_id()))
            .collect();
        let module: Module = Self::module_with_functions(
            TypeRegistry::new(),
            Vec::new(),
            body,
            parameters,
            Some(&values),
            functions,
            host_functions,
        );
        let program: Program = Compiler::compile(&module, "main").unwrap();
        let mut registry: HostRegistry<()> = HostRegistry::new();
        let signature: HostSignature = HostSignature::new(vec![HostType::Float64], HostType::Float64);
        registry
            .register("halve", signature, |_: &(), arguments: &[Value]| match &arguments[0] {
                Value::Float(number) => Ok(Value::Float(number / 2.0)),
                other => Err(HostError::new(format!("not a float: {other:?}"))),
            })
            .unwrap();
        let bound = registry.bind(&program).unwrap();
        let result: Result<Value, VmError> =
            CarbideVm::new().execute_with_context_and_gas(&bound, &(), Gas::new(1_000_000));
        assert!(
            matches!(
                result,
                Ok(Value::Float(_)) | Err(VmError::DivideByZero | VmError::NegativeSquareRoot)
            ),
            "{result:?}"
        );
    }

    /// Pushes the nodes that build a value of the type: a sample literal, or a struct, the first variant of an enum,
    /// or a new-type made of such values.
    fn push_sample(registry: &TypeRegistry, type_id: TypeId, builder: &mut AstBuilder) {
        let spec: NodeSpec = match &*registry.get_kind(type_id).unwrap() {
            TypeKind::Struct(definition) => {
                for field in definition.fields() {
                    Self::push_sample(registry, field.type_id(), builder);
                }
                NodeSpec::construct_struct(type_id, ChildCount::of_len(definition.fields().len()))
            }
            TypeKind::Enum(definition) => {
                let (variant_index, first_variant): (VariantIndex, &VariantDef) =
                    definition.indexed_variants().next().unwrap();
                for payload in first_variant.payload_types() {
                    Self::push_sample(registry, *payload, builder);
                }
                NodeSpec::construct_enum(
                    type_id,
                    variant_index,
                    ChildCount::of_len(first_variant.payload_types().len()),
                )
            }
            TypeKind::NewType(definition) => {
                Self::push_sample(registry, definition.wrapped_type_id(), builder);
                NodeSpec::construct_new_type(type_id)
            }
            _ => NodeSpec::literal(Self::sample_value(type_id)),
        };
        builder.push(spec);
    }

    /// Compiles and runs the candidate in a module with the registry's types, with its parameters bound to sample
    /// values, and checks the kind of the value. It may fail only with arithmetic errors.
    pub(crate) fn assert_runs_with_types(
        body: &AstBuffer,
        parameters: &[ParameterDefinition],
        registry: TypeRegistry,
        defined_type_ids: Vec<TypeId>,
        expected: ValueKind,
    ) {
        let module: Module = Self::module_in(registry, defined_type_ids, body, parameters, None);
        let program: Program = Compiler::compile(&module, "main").unwrap();
        let result: Result<Value, VmError> = CarbideVm::new().execute_with_gas(&program, Gas::new(1_000_000));
        let arithmetic_failure: bool = matches!(
            result,
            Err(VmError::DivideByZero | VmError::NegativeSquareRoot | VmError::IntegerOverflow)
        );
        assert!(
            arithmetic_failure
                || result
                    .as_ref()
                    .is_ok_and(|value: &Value| ValueKind::of(value) == expected),
            "{result:?} is not a {expected:?}"
        );
    }

    pub(crate) fn program(body: &AstBuffer, parameters: &[ParameterDefinition], values: &[LiteralValue]) -> Program {
        Compiler::compile(&Self::module(body, parameters, values), "main").unwrap()
    }

    pub(crate) fn run(
        body: &AstBuffer,
        parameters: &[ParameterDefinition],
        values: &[LiteralValue],
        gas: Gas,
    ) -> Result<Value, VmError> {
        CarbideVm::new().execute_with_gas(&Self::program(body, parameters, values), gas)
    }

    /// Like `run`, with the gas that the run used.
    pub(crate) fn run_measured(
        body: &AstBuffer,
        parameters: &[ParameterDefinition],
        values: &[LiteralValue],
        gas_limit: Gas,
    ) -> (Result<Value, VmError>, Gas) {
        let mut vm: CarbideVm = CarbideVm::new();
        let result: Result<Value, VmError> = vm.execute_with_gas(&Self::program(body, parameters, values), gas_limit);
        (result, vm.gas_used())
    }

    /// Compiles and runs the candidate on sample values. It must compile, and it may fail only with errors that the
    /// candidate's arithmetic can cause.
    pub(crate) fn assert_runs_as(body: &AstBuffer, parameters: &[ParameterDefinition], type_id: TypeId) {
        assert_eq!(body.root().type_id(), type_id);
        let values: Vec<LiteralValue> = parameters
            .iter()
            .map(|parameter: &ParameterDefinition| Self::sample_value(parameter.type_id()))
            .collect();
        let result: Result<Value, VmError> = Self::run(body, parameters, &values, Gas::new(1_000_000));
        let arithmetic_failure: bool = matches!(
            result,
            Err(VmError::DivideByZero | VmError::NegativeSquareRoot | VmError::IntegerOverflow)
        );
        assert!(
            arithmetic_failure
                || result
                    .as_ref()
                    .is_ok_and(|value: &Value| Self::has_type(value, type_id)),
            "{result:?} is not a value of type {type_id:?}"
        );
    }

    fn has_type(value: &Value, type_id: TypeId) -> bool {
        let expected: ValueKind = match type_id {
            TypeId::BOOL => ValueKind::Bool,
            TypeId::F64 => ValueKind::Float,
            TypeId::I32 => ValueKind::Int,
            _ => ValueKind::UInt,
        };
        ValueKind::of(value) == expected
    }
}

/// Types of a small geometry domain, registered in the same order every time so that their ids are the same in every
/// registry that `registry` makes.
pub(crate) struct Geometry {
    pub(crate) point: TypeId,
    pub(crate) shape: TypeId,
    pub(crate) meters: TypeId,
    pub(crate) optional_float: TypeId,
    pub(crate) floats: TypeId,
}

impl Geometry {
    pub(crate) fn registry() -> (TypeRegistry, Self) {
        let registry: TypeRegistry = TypeRegistry::new();
        let point: TypeId = registry
            .register_struct(StructDef::new(
                "Point",
                vec![FieldDef::new("x", TypeId::F64), FieldDef::new("y", TypeId::F64)],
            ))
            .unwrap();
        let shape: TypeId = registry
            .register_enum(EnumDef::new(
                "Shape",
                vec![
                    VariantDef::new("Circle", vec![TypeId::F64]),
                    VariantDef::new("Corner", vec![point]),
                    VariantDef::new("Nothing", vec![]),
                ],
            ))
            .unwrap();
        let meters: TypeId = registry
            .register_new_type(NewTypeDef::new("Meters", TypeId::F64))
            .unwrap();
        let optional_float: TypeId = registry.get_or_register_option(TypeId::F64);
        let floats: TypeId = registry.get_or_register_list(TypeId::F64);
        (
            registry,
            Self {
                point,
                shape,
                meters,
                optional_float,
                floats,
            },
        )
    }

    pub(crate) fn type_ids(&self) -> Vec<TypeId> {
        vec![self.point, self.shape, self.meters, self.optional_float, self.floats]
    }

    /// The types that the program itself defines, which the module lists apart from the registry's others.
    pub(crate) fn defined_type_ids(&self) -> Vec<TypeId> {
        vec![self.point, self.shape, self.meters]
    }
}

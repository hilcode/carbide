use crate::buffer::AstBuffer;
use crate::name::{FunctionName, VariableName};
use carbide_types::{TypeId, TypeRegistry};
use std::fmt::Debug;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;

/// A function parameter, with its declared type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterDefinition {
    name: VariableName,
    type_id: TypeId,
}

impl ParameterDefinition {
    pub fn new(name: impl Into<VariableName>, type_id: TypeId) -> Self {
        Self {
            name: name.into(),
            type_id,
        }
    }

    #[must_use]
    pub fn name(&self) -> &VariableName {
        &self.name
    }

    #[must_use]
    pub fn type_id(&self) -> TypeId {
        self.type_id
    }
}

/// A function with its signature and its body. The type of the body is the return type.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionDefinition {
    name: FunctionName,
    parameters: Vec<ParameterDefinition>,
    return_type_id: TypeId,
    body: AstBuffer,
}

impl FunctionDefinition {
    pub fn new(
        name: impl Into<FunctionName>,
        parameters: Vec<ParameterDefinition>,
        return_type_id: TypeId,
        body: AstBuffer,
    ) -> Self {
        Self {
            name: name.into(),
            parameters,
            return_type_id,
            body,
        }
    }

    #[must_use]
    pub fn name(&self) -> &FunctionName {
        &self.name
    }

    #[must_use]
    pub fn parameters(&self) -> &[ParameterDefinition] {
        &self.parameters
    }

    #[must_use]
    pub fn return_type_id(&self) -> TypeId {
        self.return_type_id
    }

    #[must_use]
    pub fn body(&self) -> &AstBuffer {
        &self.body
    }
}

/// A program: its type definitions and its functions.
pub struct Module {
    registry: TypeRegistry,
    defined_type_ids: Vec<TypeId>,
    functions: Vec<FunctionDefinition>,
}

impl Module {
    /// `defined_type_ids` lists the types that the program itself defines, in source order. The registry may
    /// know more types, such as the primitive ones.
    #[must_use]
    pub fn new(registry: TypeRegistry, defined_type_ids: Vec<TypeId>, functions: Vec<FunctionDefinition>) -> Self {
        Self {
            registry,
            defined_type_ids,
            functions,
        }
    }

    #[must_use]
    pub fn registry(&self) -> &TypeRegistry {
        &self.registry
    }

    #[must_use]
    pub fn defined_type_ids(&self) -> &[TypeId] {
        &self.defined_type_ids
    }

    /// The functions in source order.
    #[must_use]
    pub fn functions(&self) -> &[FunctionDefinition] {
        &self.functions
    }

    #[must_use]
    pub fn find_function(&self, name: &str) -> Option<&FunctionDefinition> {
        self.functions
            .iter()
            .find(|function: &&FunctionDefinition| function.name() == name)
    }
}

impl Debug for Module {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter
            .debug_struct("Module")
            .field("defined_type_ids", &self.defined_type_ids)
            .field("functions", &self.functions)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::{FunctionDefinition, Module, ParameterDefinition};
    use crate::buffer::{AstBuffer, AstBuilder};
    use crate::literal::LiteralValue;
    use crate::node::NodeSpec;
    use carbide_types::{StructDef, TypeId, TypeRegistry};

    fn single_node_body(node: NodeSpec) -> AstBuffer {
        let mut builder: AstBuilder = AstBuilder::new();
        builder.push(node);
        builder.finish().unwrap()
    }

    fn constant_function(name: &str) -> FunctionDefinition {
        let body: AstBuffer = single_node_body(NodeSpec::literal(LiteralValue::F64(1.0)));
        FunctionDefinition::new(name, Vec::new(), TypeId::F64, body)
    }

    #[test]
    fn test_parameter_definition() {
        let parameter: ParameterDefinition = ParameterDefinition::new("x", TypeId::BOOL);
        assert_eq!(parameter.name().as_str(), "x");
        assert_eq!(parameter.type_id(), TypeId::BOOL);
    }

    #[test]
    fn test_function_definition() {
        let parameters: Vec<ParameterDefinition> = vec![ParameterDefinition::new("x", TypeId::F64)];
        let body: AstBuffer = single_node_body(NodeSpec::variable("x", TypeId::F64));
        let function: FunctionDefinition = FunctionDefinition::new("identity", parameters.clone(), TypeId::F64, body);
        assert_eq!(function.name().as_str(), "identity");
        assert_eq!(function.parameters(), parameters.as_slice());
        assert_eq!(function.return_type_id(), TypeId::F64);
        assert_eq!(function.body().node_refs().len(), 1);
    }

    #[test]
    fn test_module_with_zero_functions() {
        let module: Module = Module::new(TypeRegistry::new(), Vec::new(), Vec::new());
        assert!(module.functions().is_empty());
        assert!(module.defined_type_ids().is_empty());
        assert!(module.find_function("main").is_none());
        assert!(module.registry().contains_type_id(TypeId::BOOL));
    }

    #[test]
    fn test_module_with_one_function() {
        let registry: TypeRegistry = TypeRegistry::new();
        let defined: Vec<TypeId> = vec![registry.register_struct(StructDef::new("Point", Vec::new())).unwrap()];
        let module: Module = Module::new(registry, defined.clone(), vec![constant_function("main")]);
        assert_eq!(module.defined_type_ids(), defined.as_slice());
        assert_eq!(module.functions().len(), 1);
        assert_eq!(module.find_function("main").unwrap().name().as_str(), "main");
        assert!(module.find_function("other").is_none());
    }

    #[test]
    fn test_module_with_many_functions_keeps_source_order() {
        let functions: Vec<FunctionDefinition> = ["first", "second", "third"]
            .into_iter()
            .map(constant_function)
            .collect();
        let module: Module = Module::new(TypeRegistry::new(), Vec::new(), functions);
        let names: Vec<&str> = module
            .functions()
            .iter()
            .map(|function: &FunctionDefinition| function.name().as_str())
            .collect();
        assert_eq!(names, vec!["first", "second", "third"]);
        assert_eq!(module.find_function("third").unwrap().name().as_str(), "third");
        assert!(format!("{module:?}").starts_with("Module"));
    }
}

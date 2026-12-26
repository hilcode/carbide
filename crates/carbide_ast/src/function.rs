use crate::buffer::AstBuffer;
use crate::name::{FunctionName, VariableName};
use carbide_types::{PartList, TypeId, VacantPart};

/// A function parameter, with its declared type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterDefinition {
    name: VariableName,
    type_id: TypeId,
}

impl ParameterDefinition {
    const fn new(name: VariableName, type_id: TypeId) -> Self {
        Self { name, type_id }
    }

    #[must_use]
    pub const fn name(&self) -> &VariableName {
        &self.name
    }

    #[must_use]
    pub const fn type_id(&self) -> TypeId {
        self.type_id
    }
}

/// What a caller of a function needs to know about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionSignature {
    parameters: Vec<ParameterDefinition>,
    return_type_id: TypeId,
}

impl FunctionSignature {
    #[must_use]
    pub const fn parameters(&self) -> &[ParameterDefinition] {
        self.parameters.as_slice()
    }

    #[must_use]
    pub const fn return_type_id(&self) -> TypeId {
        self.return_type_id
    }
}

/// Builds a `FunctionSignature` one parameter at a time.
#[derive(Debug, Default)]
pub struct FunctionSignatureBuilder {
    parameters: PartList<VariableName, ParameterDefinition>,
}

impl FunctionSignatureBuilder {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The place for a parameter called `name`, or `None` if there is a parameter of that name already.
    pub fn vacant_parameter(&mut self, name: VariableName) -> Option<VacantParameter<'_>> {
        self.parameters.vacant(name).map(VacantParameter)
    }

    #[must_use]
    pub fn finish(self, return_type_id: TypeId) -> FunctionSignature {
        FunctionSignature {
            parameters: self.parameters.finish(),
            return_type_id,
        }
    }
}

/// A parameter whose name is free, and whose type is still to be given.
#[derive(Debug)]
pub struct VacantParameter<'builder>(VacantPart<'builder, VariableName, ParameterDefinition>);

impl VacantParameter<'_> {
    pub fn declare(self, type_id: TypeId) {
        self.0
            .fill(|name: VariableName| ParameterDefinition::new(name, type_id));
    }
}

/// A function with its signature and its body.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionDefinition {
    name: FunctionName,
    signature: FunctionSignature,
    body: AstBuffer,
}

impl FunctionDefinition {
    #[must_use]
    pub const fn new(name: FunctionName, signature: FunctionSignature, body: AstBuffer) -> Self {
        Self { name, signature, body }
    }

    #[must_use]
    pub const fn name(&self) -> &FunctionName {
        &self.name
    }

    #[must_use]
    pub const fn signature(&self) -> &FunctionSignature {
        &self.signature
    }

    #[must_use]
    pub const fn body(&self) -> &AstBuffer {
        &self.body
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::AstBuilder;
    use crate::literal::LiteralValue;
    use crate::node::NodeSpec;

    #[test]
    fn test_parameters_are_added_in_order_under_free_names() {
        let name: fn(&str) -> VariableName = |name: &str| VariableName::new(name).unwrap();
        assert!(FunctionSignatureBuilder::new()
            .finish(TypeId::I32)
            .parameters()
            .is_empty());
        let mut builder: FunctionSignatureBuilder = FunctionSignatureBuilder::new();
        builder.vacant_parameter(name("x")).unwrap().declare(TypeId::F64);
        assert!(builder.vacant_parameter(name("x")).is_none());
        builder.vacant_parameter(name("y")).unwrap().declare(TypeId::BOOL);
        assert_eq!(
            builder.finish(TypeId::I32).parameters(),
            [
                ParameterDefinition::new(name("x"), TypeId::F64),
                ParameterDefinition::new(name("y"), TypeId::BOOL)
            ]
        );
    }

    #[test]
    fn test_function_keeps_its_parts() {
        let body: AstBuffer = AstBuilder::new()
            .push(NodeSpec::literal(LiteralValue::I32(1)))
            .finish()
            .unwrap();
        let mut builder: FunctionSignatureBuilder = FunctionSignatureBuilder::new();
        builder
            .vacant_parameter(VariableName::new("x").unwrap())
            .unwrap()
            .declare(TypeId::F64);
        let signature: FunctionSignature = builder.finish(TypeId::I32);
        let parameter: &ParameterDefinition = &signature.parameters()[0];
        assert_eq!(parameter.name(), &VariableName::new("x").unwrap());
        assert_eq!(parameter.type_id(), TypeId::F64);
        assert_eq!(signature.return_type_id(), TypeId::I32);
        let function: FunctionDefinition =
            FunctionDefinition::new(FunctionName::new("one").unwrap(), signature.clone(), body.clone());
        assert_eq!(function.name(), &FunctionName::new("one").unwrap());
        assert_eq!(function.signature(), &signature);
        assert_eq!(function.body(), &body);
    }
}

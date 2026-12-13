use carbide_ast::{FunctionName, HostFunctionDefinition, Module, ParameterDefinition};
use carbide_types::{PrimitiveType, TypeId, TypeKind, TypeRegistry};
use carbide_vm::{HostFunctionEntry, HostSignature, HostType};
use std::collections::HashMap;

/// The host functions that a program calls, numbered in the order of their first call. Each is entered with the
/// signature that the module declares for it.
pub(crate) struct HostFunctions {
    signatures: HashMap<FunctionName, HostSignature>,
    entries: Vec<HostFunctionEntry>,
    indexes: HashMap<FunctionName, u32>,
}

impl HostFunctions {
    /// Prepares the signatures of the host functions that `module` declares, called or not.
    pub(crate) fn new(module: &Module) -> Self {
        let signatures: HashMap<FunctionName, HostSignature> = module
            .host_functions()
            .iter()
            .map(|definition: &HostFunctionDefinition| {
                (
                    definition.name().clone(),
                    Self::signature_of(definition, module.registry()),
                )
            })
            .collect();
        Self {
            signatures,
            entries: Vec::new(),
            indexes: HashMap::new(),
        }
    }

    /// The index of `function_name`, which the checker has matched to a declaration. The function is entered the
    /// first time it is asked for.
    pub(crate) fn index_of(&mut self, function_name: &FunctionName) -> u32 {
        if let Some(&index) = self.indexes.get(function_name) {
            return index;
        }
        let signature: HostSignature = self
            .signatures
            .get(function_name)
            .expect("the checker only lets a program call the host functions that it declares")
            .clone();
        let index: u32 = u32::try_from(self.entries.len()).expect("a program calls at most `u32::MAX` host functions");
        self.entries
            .push(HostFunctionEntry::new(function_name.to_string().into(), signature));
        self.indexes.insert(function_name.clone(), index);
        index
    }

    pub(crate) fn into_entries(self) -> Vec<HostFunctionEntry> {
        self.entries
    }

    fn signature_of(definition: &HostFunctionDefinition, registry: &TypeRegistry) -> HostSignature {
        let parameter_types: Vec<HostType> = definition
            .parameters()
            .iter()
            .map(|parameter: &ParameterDefinition| Self::host_type(registry, parameter.type_id()))
            .collect();
        HostSignature::new(parameter_types, Self::host_type(registry, definition.return_type_id()))
    }

    /// The type of a host function's argument or result as the VM tells it apart. New-types are stored as the value
    /// that they wrap.
    fn host_type(registry: &TypeRegistry, type_id: TypeId) -> HostType {
        Self::try_host_type(registry, type_id).expect("the checker only allows primitive types for host functions")
    }

    fn try_host_type(registry: &TypeRegistry, type_id: TypeId) -> Option<HostType> {
        match &*registry
            .get_kind(type_id)
            .expect("the types of a checked module are registered")
        {
            TypeKind::Primitive(primitive) => Some(Self::primitive_type(*primitive)),
            TypeKind::NewType(definition) => Self::try_host_type(registry, definition.wrapped_type_id()),
            TypeKind::Struct(_)
            | TypeKind::Enum(_)
            | TypeKind::Option(_)
            | TypeKind::List(_)
            | TypeKind::Map(..)
            | TypeKind::Set(_) => None,
        }
    }

    fn primitive_type(primitive: PrimitiveType) -> HostType {
        match primitive {
            PrimitiveType::Unit => HostType::Unit,
            PrimitiveType::Bool => HostType::Bool,
            PrimitiveType::I8 => HostType::Int8,
            PrimitiveType::I16 => HostType::Int16,
            PrimitiveType::I32 => HostType::Int32,
            PrimitiveType::I64 => HostType::Int64,
            PrimitiveType::I128 => HostType::Int128,
            PrimitiveType::U8 => HostType::Word8,
            PrimitiveType::U16 => HostType::Word16,
            PrimitiveType::U32 => HostType::Word32,
            PrimitiveType::U64 => HostType::Word64,
            PrimitiveType::U128 => HostType::Word128,
            PrimitiveType::F32 => HostType::Float32,
            PrimitiveType::F64 => HostType::Float64,
            PrimitiveType::Char => HostType::Char,
            PrimitiveType::String => HostType::String,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::HostFunctions;
    use carbide_types::{TypeId, TypeRegistry};
    use carbide_vm::HostType;

    #[test]
    fn test_only_primitive_types_have_a_host_type() {
        let registry: TypeRegistry = TypeRegistry::new();
        let list: TypeId = registry.get_or_register_list(TypeId::I64);
        assert_eq!(
            HostFunctions::try_host_type(&registry, TypeId::I64),
            Some(HostType::Int64)
        );
        assert_eq!(HostFunctions::try_host_type(&registry, list), None);
    }
}

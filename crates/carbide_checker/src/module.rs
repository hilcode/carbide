use carbide_ast::FunctionDefinition;
use carbide_types::{FunctionName, SourceMap, TypeId, TypeKind, TypeRegistry};
use std::sync::Arc;

/// A program that has been checked: its type definitions and its functions. Only a `Checker` makes one.
pub struct Module {
    registry: TypeRegistry,
    defined_type_ids: Vec<TypeId>,
    functions: Vec<FunctionDefinition>,
    source_map: SourceMap,
}

impl Module {
    /// `defined_type_ids` lists the types that the program itself defines, in source order. The registry also
    /// knows the primitive types.
    pub(crate) const fn new(
        registry: TypeRegistry,
        defined_type_ids: Vec<TypeId>,
        functions: Vec<FunctionDefinition>,
        source_map: SourceMap,
    ) -> Self {
        Self {
            registry,
            defined_type_ids,
            functions,
            source_map,
        }
    }

    /// The type that `type_id` stands for.
    #[must_use]
    pub fn type_kind(&self, type_id: TypeId) -> Arc<TypeKind> {
        self.registry.get_kind(type_id)
    }

    #[must_use]
    pub const fn defined_type_ids(&self) -> &[TypeId] {
        self.defined_type_ids.as_slice()
    }

    /// Where the nodes of the function bodies were written.
    #[must_use]
    pub const fn source_map(&self) -> &SourceMap {
        &self.source_map
    }

    /// The functions in source order.
    #[must_use]
    pub const fn functions(&self) -> &[FunctionDefinition] {
        self.functions.as_slice()
    }

    /// The function called `name`, if the program defines one.
    #[must_use]
    pub fn function(&self, name: &FunctionName) -> Option<&FunctionDefinition> {
        self.functions
            .iter()
            .find(|function: &&FunctionDefinition| function.name() == name)
    }
}

use crate::constants::ConstantRanges;
use crate::error::GpError;
use crate::scope::{Binding, Scope};
use carbide_ast::{
    AstBuffer, BinaryOperator, Callee, FunctionDefinition, FunctionName, FunctionReference, HostFunctionDefinition,
    Module, NodeKind, Operator, ParameterDefinition, UnaryOperator, VariableName,
};
use carbide_types::{FieldDef, StructDef, TypeId, TypeKind, TypeRegistry, VariantDef, VariantIndex};
use smallvec::{smallvec, SmallVec};
use std::collections::HashSet;

/// A way to build a value from other values: a struct from its fields, one variant of an enum from its payload, a
/// new-type from the value that it wraps, an empty collection, a field of a struct, or the call of a function.
#[derive(Debug, Clone, PartialEq)]
pub struct Construction {
    result_type_id: TypeId,
    kind: NodeKind,
    operand_type_ids: SmallVec<[TypeId; 2]>,
}

impl Construction {
    #[must_use]
    pub fn result_type_id(&self) -> TypeId {
        self.result_type_id
    }

    #[must_use]
    pub fn kind(&self) -> &NodeKind {
        &self.kind
    }

    #[must_use]
    pub fn operand_type_ids(&self) -> &[TypeId] {
        &self.operand_type_ids
    }
}

/// The building blocks from which candidates are made: the parameters of the candidate function, and which
/// operators, terminals, and constants may appear in a candidate that is generated. By default everything is
/// allowed.
///
/// Restricting the operators (`allow_operators`, the `allow-operators` of a domain) also stops conditionals from
/// being generated, because a restricted domain lists everything that it may use that is not a terminal; add them
/// again with `with_conditionals`.
#[derive(Debug, Clone, PartialEq)]
pub struct Vocabulary {
    parameters: Vec<ParameterDefinition>,
    terminals: Vec<VariableName>,
    operators: Vec<Operator>,
    conditionals: bool,
    constants: Option<ConstantRanges>,
    constructions: Vec<Construction>,
    calls: Vec<Construction>,
}

impl Vocabulary {
    /// A vocabulary of every operator, conditionals, constants in their default ranges, and the given parameters as
    /// terminals.
    #[must_use]
    pub fn new(parameters: Vec<ParameterDefinition>) -> Self {
        let terminals: Vec<VariableName> = parameters
            .iter()
            .map(|parameter: &ParameterDefinition| parameter.name().clone())
            .collect();
        let operators: Vec<Operator> = UnaryOperator::ALL
            .into_iter()
            .map(Operator::from)
            .chain(BinaryOperator::ALL.into_iter().map(Operator::from))
            .collect();
        Self {
            parameters,
            terminals,
            operators,
            conditionals: true,
            constants: Some(ConstantRanges::default()),
            constructions: Vec::new(),
            calls: Vec::new(),
        }
    }

    /// Allows only these operators, and no conditionals.
    #[must_use]
    pub fn allow_operators(mut self, operators: impl IntoIterator<Item = Operator>) -> Self {
        self.operators = Vec::new();
        for operator in operators {
            if !self.operators.contains(&operator) {
                self.operators.push(operator);
            }
        }
        self.conditionals = false;
        self
    }

    /// Allows only these parameters as terminals. Fails if one of them is not a parameter.
    pub fn allow_terminals(mut self, terminals: impl IntoIterator<Item = VariableName>) -> Result<Self, GpError> {
        let mut allowed: Vec<VariableName> = Vec::new();
        for terminal in terminals {
            if !self
                .parameters
                .iter()
                .any(|parameter: &ParameterDefinition| parameter.name() == &terminal)
            {
                return Err(GpError::UnknownTerminal(terminal));
            }
            if !allowed.contains(&terminal) {
                allowed.push(terminal);
            }
        }
        self.terminals = allowed;
        Ok(self)
    }

    #[must_use]
    pub fn with_conditionals(mut self, conditionals: bool) -> Self {
        self.conditionals = conditionals;
        self
    }

    /// The ranges of the constants that may appear as terminals, or `None` for no constants.
    #[must_use]
    pub fn with_constants(mut self, constants: Option<ConstantRanges>) -> Self {
        self.constants = constants;
        self
    }

    /// Lets generated candidates build and take apart values of these types, which the registry knows: structs
    /// (construction and field access), enums (one construction per variant), new-types, `Option`s (`None` and
    /// `Some`), and empty lists, maps, and sets. A type that is not listed gets no constructions; a type that a
    /// construction needs but that is not listed can only come from a terminal.
    #[must_use]
    pub fn with_types(mut self, registry: &TypeRegistry, type_ids: &[TypeId]) -> Self {
        self.constructions = Vec::new();
        for type_id in type_ids {
            if let Some(kind) = registry.get_kind(*type_id) {
                self.constructions.extend(Self::constructions_of(*type_id, &kind));
            }
        }
        self
    }

    fn constructions_of(type_id: TypeId, kind: &TypeKind) -> Vec<Construction> {
        let construction = |kind: NodeKind, result_type_id: TypeId, operands: SmallVec<[TypeId; 2]>| Construction {
            result_type_id,
            kind,
            operand_type_ids: operands,
        };
        match kind {
            TypeKind::Struct(definition) => Self::struct_constructions(type_id, definition),
            TypeKind::Enum(definition) => definition
                .indexed_variants()
                .map(|(variant_index, variant): (VariantIndex, &VariantDef)| {
                    let kind: NodeKind = NodeKind::ConstructEnum {
                        enum_type_id: type_id,
                        variant_index,
                    };
                    construction(kind, type_id, variant.payload_types().iter().copied().collect())
                })
                .collect(),
            TypeKind::NewType(definition) => vec![construction(
                NodeKind::ConstructNewType { new_type_id: type_id },
                type_id,
                smallvec![definition.wrapped_type_id()],
            )],
            TypeKind::Option(element) => vec![
                construction(
                    NodeKind::ConstructEnum {
                        enum_type_id: type_id,
                        variant_index: VariantIndex::NONE,
                    },
                    type_id,
                    SmallVec::new(),
                ),
                construction(
                    NodeKind::ConstructEnum {
                        enum_type_id: type_id,
                        variant_index: VariantIndex::SOME,
                    },
                    type_id,
                    smallvec![*element],
                ),
            ],
            TypeKind::List(_) => vec![construction(NodeKind::EmptyList, type_id, SmallVec::new())],
            TypeKind::Map(..) => vec![construction(NodeKind::EmptyMap, type_id, SmallVec::new())],
            TypeKind::Set(_) => vec![construction(NodeKind::EmptySet, type_id, SmallVec::new())],
            TypeKind::Primitive(_) => Vec::new(),
        }
    }

    fn struct_constructions(type_id: TypeId, definition: &StructDef) -> Vec<Construction> {
        let fields: &[FieldDef] = definition.fields();
        let mut constructions: Vec<Construction> = vec![Construction {
            result_type_id: type_id,
            kind: NodeKind::ConstructStruct {
                struct_type_id: type_id,
            },
            operand_type_ids: fields.iter().map(FieldDef::type_id).collect(),
        }];
        for (index, field) in fields.iter().enumerate() {
            constructions.push(Construction {
                result_type_id: field.type_id(),
                kind: NodeKind::FieldAccess {
                    field_index: index as u16,
                },
                operand_type_ids: smallvec![type_id],
            });
        }
        constructions
    }

    /// Lets generated candidates call the functions of `module` and the host functions that it declares, except for
    /// the function `target` that is being evolved and every function that could call it, directly or through
    /// others (`map` and `fold` count), because a call cycle is an error.
    #[must_use]
    pub fn with_functions_of(mut self, module: &Module, target: &str) -> Self {
        let excluded: HashSet<FunctionName> = Self::functions_reaching(module, target);
        let functions = module
            .functions()
            .iter()
            .filter(|function: &&FunctionDefinition| !excluded.contains(function.name()))
            .map(|function: &FunctionDefinition| {
                Self::call(
                    Callee::Function(function.name().clone()),
                    function.return_type_id(),
                    function.parameters(),
                )
            });
        let host_functions = module.host_functions().iter().map(|function: &HostFunctionDefinition| {
            Self::call(
                Callee::Host(function.name().clone()),
                function.return_type_id(),
                function.parameters(),
            )
        });
        self.calls = functions.chain(host_functions).collect();
        self
    }

    fn call(callee: Callee, return_type_id: TypeId, parameters: &[ParameterDefinition]) -> Construction {
        Construction {
            result_type_id: return_type_id,
            kind: NodeKind::Call { callee },
            operand_type_ids: parameters.iter().map(ParameterDefinition::type_id).collect(),
        }
    }

    /// `target` and the functions of the module that use it, and those that use them, and so on.
    fn functions_reaching(module: &Module, target: &str) -> HashSet<FunctionName> {
        let mut reaching: HashSet<FunctionName> = HashSet::from([FunctionName::new(target)]);
        loop {
            let found: Vec<FunctionName> = module
                .functions()
                .iter()
                .filter(|function: &&FunctionDefinition| {
                    !reaching.contains(function.name()) && Self::uses_any(function.body(), &reaching)
                })
                .map(|function: &FunctionDefinition| function.name().clone())
                .collect();
            if found.is_empty() {
                return reaching;
            }
            reaching.extend(found);
        }
    }

    fn uses_any(body: &AstBuffer, functions: &HashSet<FunctionName>) -> bool {
        body.tree_preorder().any(|node| match node.kind() {
            NodeKind::Call {
                callee: Callee::Function(name),
            }
            | NodeKind::Map {
                function: FunctionReference::Defined(name),
            }
            | NodeKind::Fold {
                function: FunctionReference::Defined(name),
            } => functions.contains(name),
            _ => false,
        })
    }

    /// The ways to build values of the types given to `with_types`.
    #[must_use]
    pub fn constructions(&self) -> &[Construction] {
        &self.constructions
    }

    /// The calls that `with_functions_of` allows.
    #[must_use]
    pub fn calls(&self) -> &[Construction] {
        &self.calls
    }

    #[must_use]
    pub fn parameters(&self) -> &[ParameterDefinition] {
        &self.parameters
    }

    /// The parameters that a generated candidate may refer to.
    #[must_use]
    pub fn terminals(&self) -> &[VariableName] {
        &self.terminals
    }

    #[must_use]
    pub fn operators(&self) -> &[Operator] {
        &self.operators
    }

    #[must_use]
    pub fn conditionals(&self) -> bool {
        self.conditionals
    }

    #[must_use]
    pub fn constants(&self) -> Option<&ConstantRanges> {
        self.constants.as_ref()
    }

    /// The scope at the root of a candidate: its parameters.
    #[must_use]
    pub fn root_scope(&self) -> Scope {
        Scope::new(
            self.parameters
                .iter()
                .map(|parameter: &ParameterDefinition| Binding::new(parameter.name().clone(), parameter.type_id()))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::Vocabulary;
    use crate::constants::ConstantRanges;
    use crate::error::GpError;
    use carbide_ast::{BinaryOperator, Operator, ParameterDefinition, UnaryOperator, VariableName};
    use carbide_types::TypeId;

    fn parameters() -> Vec<ParameterDefinition> {
        vec![
            ParameterDefinition::new("in0", TypeId::BOOL),
            ParameterDefinition::new("in1", TypeId::BOOL),
        ]
    }

    #[test]
    fn test_by_default_everything_is_allowed() {
        let vocabulary: Vocabulary = Vocabulary::new(parameters());
        assert_eq!(vocabulary.operators().len(), 16);
        assert_eq!(
            vocabulary.terminals(),
            &[VariableName::new("in0"), VariableName::new("in1")]
        );
        assert!(vocabulary.conditionals());
        assert_eq!(vocabulary.constants(), Some(&ConstantRanges::default()));
        assert_eq!(vocabulary.parameters().len(), 2);
    }

    #[test]
    fn test_a_vocabulary_without_parameters() {
        let vocabulary: Vocabulary = Vocabulary::new(Vec::new());
        assert!(vocabulary.terminals().is_empty());
        assert!(vocabulary.root_scope().bindings().is_empty());
    }

    #[test]
    fn test_allowing_operators_replaces_the_set_and_removes_duplicates_and_conditionals() {
        let vocabulary: Vocabulary = Vocabulary::new(parameters()).allow_operators([
            Operator::Binary(BinaryOperator::And),
            Operator::Unary(UnaryOperator::Not),
            Operator::Binary(BinaryOperator::And),
        ]);
        assert_eq!(
            vocabulary.operators(),
            &[
                Operator::Binary(BinaryOperator::And),
                Operator::Unary(UnaryOperator::Not)
            ]
        );
        assert!(!vocabulary.conditionals());
        assert!(vocabulary.with_conditionals(true).conditionals());
    }

    #[test]
    fn test_allowing_no_operators() {
        let vocabulary: Vocabulary = Vocabulary::new(parameters()).allow_operators([]);
        assert!(vocabulary.operators().is_empty());
    }

    #[test]
    fn test_allowing_terminals_replaces_the_set() {
        let vocabulary: Vocabulary = Vocabulary::new(parameters())
            .allow_terminals([VariableName::new("in1"), VariableName::new("in1")])
            .unwrap();
        assert_eq!(vocabulary.terminals(), &[VariableName::new("in1")]);
        let none: Vocabulary = Vocabulary::new(parameters()).allow_terminals([]).unwrap();
        assert!(none.terminals().is_empty());
        assert_eq!(none.root_scope().bindings().len(), 2);
    }

    #[test]
    fn test_a_terminal_must_be_a_parameter() {
        let result: Result<Vocabulary, GpError> =
            Vocabulary::new(parameters()).allow_terminals([VariableName::new("in9")]);
        assert_eq!(result, Err(GpError::UnknownTerminal(VariableName::new("in9"))));
    }

    #[test]
    fn test_constants_can_be_switched_off() {
        assert_eq!(Vocabulary::new(parameters()).with_constants(None).constants(), None);
    }
}

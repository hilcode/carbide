use crate::constants::ConstantRanges;
use crate::error::GpError;
use crate::grammar::{Grammar, Production};
use crate::random_source::RandomSource;
use crate::scope::Scope;
use crate::vocabulary::Vocabulary;
use carbide_ast::{AstBuffer, AstBuilder, ChildCount, NodeKind, NodeSpec};
use carbide_types::TypeId;

/// How a random tree is grown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrowthMethod {
    /// Every branch reaches the maximum height, unless the type cannot be built from operators any more.
    Full,
    /// A branch may end in a terminal before it reaches the maximum height.
    Grow,
}

/// Builds random expressions from a vocabulary. Whatever it builds is well typed, uses only what the vocabulary
/// allows, and refers only to variables that are visible in the scope that it was made for.
#[derive(Debug, Clone)]
pub struct Generator {
    grammar: Grammar,
    constants: Option<ConstantRanges>,
}

impl Generator {
    /// A generator for expressions that stand where `scope` is visible. For the root of a candidate that is
    /// `Vocabulary::root_scope`.
    #[must_use]
    pub fn new(vocabulary: &Vocabulary, scope: &Scope) -> Self {
        Self {
            grammar: Grammar::new(vocabulary, scope),
            constants: vocabulary.constants().cloned(),
        }
    }

    /// An expression of the type that is at most `maximum_height` levels high (a single node is one level). If the
    /// vocabulary cannot build the type in so few levels, builds the smallest tree that it can.
    pub fn generate(
        &self,
        type_id: TypeId,
        maximum_height: usize,
        method: GrowthMethod,
        random: &mut RandomSource,
    ) -> Result<AstBuffer, GpError> {
        let smallest: usize = self
            .grammar
            .smallest_height(type_id)
            .ok_or(GpError::CannotGenerate(type_id))?;
        let mut builder: AstBuilder = AstBuilder::new();
        self.build(type_id, maximum_height.max(smallest), method, random, &mut builder)?;
        Ok(builder.finish()?)
    }

    /// `size` expressions of the type, with maximum heights that go from 2 up to `maximum_height` and start over, and
    /// that alternate between the full and the grow method (ramped half-and-half).
    pub fn seed_population(
        &self,
        type_id: TypeId,
        size: usize,
        maximum_height: usize,
        random: &mut RandomSource,
    ) -> Result<Vec<AstBuffer>, GpError> {
        let heights: usize = maximum_height.saturating_sub(1).max(1);
        let mut population: Vec<AstBuffer> = Vec::with_capacity(size);
        for index in 0..size {
            let height: usize = 2 + (index / 2) % heights;
            let method: GrowthMethod = if index % 2 == 0 {
                GrowthMethod::Full
            } else {
                GrowthMethod::Grow
            };
            population.push(self.generate(type_id, height, method, random)?);
        }
        Ok(population)
    }

    fn build(
        &self,
        type_id: TypeId,
        height: usize,
        method: GrowthMethod,
        random: &mut RandomSource,
        builder: &mut AstBuilder,
    ) -> Result<(), GpError> {
        let production: Production = self.choose_production(type_id, height, method, random)?;
        let operand_type_ids = production.operand_type_ids(type_id);
        for &operand_type_id in &operand_type_ids {
            self.build(operand_type_id, height - 1, method, random, builder)?;
        }
        let node: NodeSpec = self.node_for(&production, type_id, ChildCount::of_len(operand_type_ids.len()), random)?;
        builder.push(node);
        Ok(())
    }

    /// Picks among the productions that fit in `height` levels. A full tree picks an operator whenever one fits.
    fn choose_production(
        &self,
        type_id: TypeId,
        height: usize,
        method: GrowthMethod,
        random: &mut RandomSource,
    ) -> Result<Production, GpError> {
        let mut candidates: Vec<&Production> = self.grammar.productions_within(type_id, height);
        if method == GrowthMethod::Full {
            let branching: Vec<&Production> = candidates
                .iter()
                .copied()
                .filter(|production: &&Production| !production.operand_type_ids(type_id).is_empty())
                .collect();
            if !branching.is_empty() {
                candidates = branching;
            }
        }
        random
            .choose(&candidates)
            .map(|production: &&Production| (*production).clone())
            .ok_or(GpError::CannotGenerate(type_id))
    }

    fn node_for(
        &self,
        production: &Production,
        type_id: TypeId,
        child_count: ChildCount,
        random: &mut RandomSource,
    ) -> Result<NodeSpec, GpError> {
        Ok(match production {
            Production::Variable(name) => NodeSpec::variable(name.clone(), type_id),
            Production::Constant => {
                let literal = self
                    .constants
                    .as_ref()
                    .and_then(|ranges: &ConstantRanges| ranges.sample(type_id, random))
                    .ok_or(GpError::CannotGenerate(type_id))?;
                NodeSpec::literal(literal)
            }
            Production::Operator { operator, .. } => NodeSpec::operator_call(*operator, type_id),
            Production::Node { kind, .. } => NodeSpec::new(type_id, kind.clone(), child_count),
            Production::Conditional => NodeSpec::new(type_id, NodeKind::IfBranch, child_count),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Generator, GrowthMethod};
    use crate::error::GpError;
    use crate::random_source::RandomSource;
    use crate::test_support::Candidates;
    use crate::vocabulary::Vocabulary;
    use carbide_ast::{
        AstBuffer, BinaryOperator, Callee, Depth, NodeKind, Operator, ParameterDefinition, UnaryOperator, VariableName,
    };
    use carbide_types::TypeId;

    fn boolean_vocabulary() -> Vocabulary {
        Vocabulary::new(vec![
            ParameterDefinition::new("in0", TypeId::BOOL),
            ParameterDefinition::new("in1", TypeId::BOOL),
            ParameterDefinition::new("in2", TypeId::BOOL),
        ])
        .allow_operators([
            Operator::Binary(BinaryOperator::And),
            Operator::Binary(BinaryOperator::Or),
            Operator::Binary(BinaryOperator::Xor),
            Operator::Unary(UnaryOperator::Not),
        ])
        .with_constants(None)
    }

    fn numeric_vocabulary() -> Vocabulary {
        Vocabulary::new(vec![
            ParameterDefinition::new("x", TypeId::F64),
            ParameterDefinition::new("count", TypeId::I32),
        ])
    }

    #[test]
    fn test_generated_trees_have_the_requested_type_and_respect_the_height() {
        let vocabulary: Vocabulary = numeric_vocabulary();
        let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
        let mut random: RandomSource = RandomSource::new(11);
        for type_id in [TypeId::F64, TypeId::I32, TypeId::BOOL, TypeId::U8] {
            for method in [GrowthMethod::Full, GrowthMethod::Grow] {
                for height in 1..=5 {
                    let tree: AstBuffer = generator.generate(type_id, height, method, &mut random).unwrap();
                    assert_eq!(tree.root().type_id(), type_id);
                    assert!(
                        tree.depth() <= Depth::of(u32::try_from(height.max(2)).unwrap()),
                        "{type_id:?} {method:?} {height}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_a_full_tree_reaches_the_maximum_height_and_a_single_level_is_a_terminal() {
        let vocabulary: Vocabulary = numeric_vocabulary();
        let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
        let mut random: RandomSource = RandomSource::new(12);
        for _ in 0..20 {
            let full: AstBuffer = generator
                .generate(TypeId::F64, 4, GrowthMethod::Full, &mut random)
                .unwrap();
            assert_eq!(full.depth(), Depth::of(4));
            let single: AstBuffer = generator
                .generate(TypeId::F64, 1, GrowthMethod::Full, &mut random)
                .unwrap();
            assert_eq!(single.node_count(), 1);
        }
    }

    #[test]
    fn test_a_height_of_zero_builds_the_smallest_tree() {
        let vocabulary: Vocabulary = numeric_vocabulary();
        let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
        let mut random: RandomSource = RandomSource::new(13);
        let tree: AstBuffer = generator
            .generate(TypeId::F64, 0, GrowthMethod::Grow, &mut random)
            .unwrap();
        assert_eq!(tree.node_count(), 1);
        let boolean: AstBuffer = generator
            .generate(TypeId::BOOL, 0, GrowthMethod::Grow, &mut random)
            .unwrap();
        assert!(boolean.node_count() >= 1);
    }

    #[test]
    fn test_a_type_that_the_vocabulary_cannot_build_is_an_error() {
        let vocabulary: Vocabulary = boolean_vocabulary();
        let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
        let mut random: RandomSource = RandomSource::new(14);
        assert_eq!(
            generator
                .generate(TypeId::F64, 3, GrowthMethod::Grow, &mut random)
                .unwrap_err(),
            GpError::CannotGenerate(TypeId::F64)
        );
    }

    #[test]
    fn test_generation_uses_only_the_allowed_operators_and_terminals() {
        let vocabulary: Vocabulary = boolean_vocabulary()
            .allow_terminals([VariableName::new("in0"), VariableName::new("in2")])
            .unwrap();
        let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
        let mut random: RandomSource = RandomSource::new(15);
        let allowed: Vec<Operator> = vocabulary.operators().to_vec();
        for _ in 0..100 {
            let tree: AstBuffer = generator
                .generate(TypeId::BOOL, 5, GrowthMethod::Grow, &mut random)
                .unwrap();
            for node in tree.tree_preorder() {
                let allowed_operator: bool = matches!(
                    node.kind(),
                    NodeKind::Call { callee: Callee::Operator(operator) } if allowed.contains(operator)
                );
                let allowed_terminal: bool = matches!(node.kind(), NodeKind::Variable(name) if name.as_str() != "in1");
                assert!(allowed_operator || allowed_terminal, "{:?}", node.kind());
            }
        }
    }

    #[test]
    fn test_constants_are_generated_only_when_allowed() {
        let with: Vocabulary = numeric_vocabulary().allow_operators([]);
        let without: Vocabulary = numeric_vocabulary().allow_operators([]).with_constants(None);
        let mut random: RandomSource = RandomSource::new(16);
        let literals = |vocabulary: &Vocabulary, random: &mut RandomSource| -> usize {
            let generator: Generator = Generator::new(vocabulary, &vocabulary.root_scope());
            (0..100)
                .map(|_: i32| generator.generate(TypeId::F64, 1, GrowthMethod::Grow, random).unwrap())
                .filter(|tree: &AstBuffer| matches!(tree.root().kind(), NodeKind::Literal(_)))
                .count()
        };
        assert!(literals(&with, &mut random) > 0);
        assert_eq!(literals(&without, &mut random), 0);
    }

    #[test]
    fn test_generated_candidates_run() {
        let vocabulary: Vocabulary = Vocabulary::new(vec![
            ParameterDefinition::new("x", TypeId::F64),
            ParameterDefinition::new("count", TypeId::I32),
            ParameterDefinition::new("byte", TypeId::U8),
            ParameterDefinition::new("flag", TypeId::BOOL),
        ]);
        let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
        let mut random: RandomSource = RandomSource::new(17);
        for type_id in [TypeId::F64, TypeId::I32, TypeId::BOOL, TypeId::U8] {
            for _ in 0..50 {
                let tree: AstBuffer = generator.generate(type_id, 5, GrowthMethod::Grow, &mut random).unwrap();
                Candidates::assert_runs_as(&tree, vocabulary.parameters(), type_id);
            }
        }
    }

    #[test]
    fn test_the_seed_population_ramps_the_height_and_alternates_the_method() {
        let vocabulary: Vocabulary = numeric_vocabulary();
        let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
        let mut random: RandomSource = RandomSource::new(18);
        let population: Vec<AstBuffer> = generator.seed_population(TypeId::F64, 12, 4, &mut random).unwrap();
        assert_eq!(population.len(), 12);
        assert!(population.iter().all(|tree: &AstBuffer| tree.depth() <= Depth::of(4)));
        // Heights 2, 2, 3, 3, 4, 4, then the ramp starts over; even positions are full trees.
        assert_eq!(population[0].depth(), Depth::of(2));
        assert_eq!(population[2].depth(), Depth::of(3));
        assert_eq!(population[4].depth(), Depth::of(4));
        assert_eq!(population[6].depth(), Depth::of(2));
        assert_eq!(
            generator.seed_population(TypeId::F64, 0, 4, &mut random).unwrap().len(),
            0
        );
        assert_eq!(
            generator.seed_population(TypeId::F64, 3, 1, &mut random).unwrap().len(),
            3
        );
    }

    #[test]
    fn test_seeding_an_unbuildable_type_is_an_error() {
        let vocabulary: Vocabulary = boolean_vocabulary();
        let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
        let mut random: RandomSource = RandomSource::new(19);
        assert!(generator.seed_population(TypeId::I8, 2, 3, &mut random).is_err());
    }

    mod constructions {
        use super::{Generator, GrowthMethod};
        use crate::error::GpError;
        use crate::random_source::RandomSource;
        use crate::scope::{Binding, Scope};
        use crate::test_support::{Candidates, Geometry};
        use crate::vocabulary::Vocabulary;
        use carbide_ast::{AstBuffer, NodeKind, NodeRef, ParameterDefinition, VariableName};
        use carbide_types::{StructDef, TypeId, TypeRegistry, VariantIndex};
        use carbide_vm::ValueKind;

        type TypeOf = fn(&Geometry) -> TypeId;

        fn vocabulary(geometry: &Geometry, registry: &TypeRegistry) -> Vocabulary {
            Vocabulary::new(vec![
                ParameterDefinition::new("x", TypeId::F64),
                ParameterDefinition::new("origin", geometry.point),
            ])
            .with_types(registry, &geometry.type_ids())
        }

        fn kinds_of(tree: &AstBuffer) -> Vec<NodeKind> {
            tree.tree_preorder()
                .map(|node: NodeRef<'_>| node.kind().clone())
                .collect()
        }

        #[test]
        fn test_structs_enums_new_types_options_and_lists_are_built_and_run() {
            let mut random: RandomSource = RandomSource::new(41);
            let cases: [(TypeOf, ValueKind); 5] = [
                (|geometry: &Geometry| geometry.point, ValueKind::Struct),
                (|geometry: &Geometry| geometry.shape, ValueKind::Enum),
                (|geometry: &Geometry| geometry.meters, ValueKind::Float),
                (|geometry: &Geometry| geometry.optional_float, ValueKind::Enum),
                (|geometry: &Geometry| geometry.floats, ValueKind::List),
            ];
            for (type_of, expected) in cases {
                for _ in 0..40 {
                    let (registry, geometry): (TypeRegistry, Geometry) = Geometry::registry();
                    let vocabulary: Vocabulary = vocabulary(&geometry, &registry);
                    let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
                    let type_id: TypeId = type_of(&geometry);
                    let tree: AstBuffer = generator.generate(type_id, 4, GrowthMethod::Grow, &mut random).unwrap();
                    assert_eq!(tree.root().type_id(), type_id);
                    Candidates::assert_runs_with_types(
                        &tree,
                        vocabulary.parameters(),
                        registry,
                        geometry.defined_type_ids(),
                        expected,
                    );
                }
            }
        }

        #[test]
        fn test_the_seed_population_builds_the_types_and_uses_the_parameters_too() {
            let (registry, geometry): (TypeRegistry, Geometry) = Geometry::registry();
            let vocabulary: Vocabulary = vocabulary(&geometry, &registry);
            let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
            let mut random: RandomSource = RandomSource::new(46);
            let population: Vec<AstBuffer> = generator.seed_population(geometry.shape, 40, 4, &mut random).unwrap();
            let kinds: Vec<NodeKind> = population.iter().flat_map(kinds_of).collect();
            let has = |wanted: fn(&NodeKind) -> bool| kinds.iter().any(wanted);
            assert!(has(|kind: &NodeKind| matches!(kind, NodeKind::ConstructEnum { .. })));
            assert!(has(|kind: &NodeKind| matches!(kind, NodeKind::ConstructStruct { .. })));
            assert!(has(|kind: &NodeKind| matches!(kind, NodeKind::FieldAccess { .. })));
            assert!(has(|kind: &NodeKind| matches!(kind, NodeKind::Variable(_))));
            for tree in population {
                Candidates::assert_runs_with_types(
                    &tree,
                    vocabulary.parameters(),
                    Geometry::registry().0,
                    geometry.defined_type_ids(),
                    ValueKind::Enum,
                );
            }
        }

        #[test]
        fn test_every_variant_of_an_enum_is_generated() {
            let (registry, geometry): (TypeRegistry, Geometry) = Geometry::registry();
            let vocabulary: Vocabulary = vocabulary(&geometry, &registry);
            let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
            let mut random: RandomSource = RandomSource::new(42);
            let mut seen: Vec<VariantIndex> = Vec::new();
            for _ in 0..100 {
                let tree: AstBuffer = generator
                    .generate(geometry.shape, 3, GrowthMethod::Grow, &mut random)
                    .unwrap();
                if let NodeKind::ConstructEnum { variant_index, .. } = tree.root().kind() {
                    if !seen.contains(variant_index) {
                        seen.push(*variant_index);
                    }
                }
            }
            seen.sort_unstable();
            assert_eq!(seen, (0..3).map(VariantIndex::for_test).collect::<Vec<VariantIndex>>());
        }

        #[test]
        fn test_a_field_of_a_struct_parameter_is_a_terminal_of_the_field_type() {
            let (registry, geometry): (TypeRegistry, Geometry) = Geometry::registry();
            let vocabulary: Vocabulary = Vocabulary::new(vec![ParameterDefinition::new("origin", geometry.point)])
                .with_types(&registry, &geometry.type_ids())
                .allow_operators([])
                .with_constants(None);
            let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
            let mut random: RandomSource = RandomSource::new(43);
            let tree: AstBuffer = generator
                .generate(TypeId::F64, 2, GrowthMethod::Full, &mut random)
                .unwrap();
            assert!(matches!(tree.root().kind(), NodeKind::FieldAccess { .. }));
            assert_eq!(tree.node_count(), 2);
            Candidates::assert_runs_with_types(
                &tree,
                vocabulary.parameters(),
                registry,
                geometry.defined_type_ids(),
                ValueKind::Float,
            );
        }

        #[test]
        fn test_without_the_types_nothing_of_them_can_be_built() {
            let (_, geometry): (TypeRegistry, Geometry) = Geometry::registry();
            let vocabulary: Vocabulary = Vocabulary::new(vec![ParameterDefinition::new("x", TypeId::F64)]);
            let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
            let mut random: RandomSource = RandomSource::new(44);
            assert_eq!(
                generator
                    .generate(geometry.point, 3, GrowthMethod::Grow, &mut random)
                    .unwrap_err(),
                GpError::CannotGenerate(geometry.point)
            );
            assert!(vocabulary.constructions().is_empty());
        }

        #[test]
        fn test_the_constructions_follow_the_definitions() {
            let (registry, geometry): (TypeRegistry, Geometry) = Geometry::registry();
            let vocabulary: Vocabulary = vocabulary(&geometry, &registry);
            // Point: constructor and two fields. Shape: three variants. Meters: one. Option: two. List: one.
            assert_eq!(vocabulary.constructions().len(), 3 + 3 + 1 + 2 + 1);
            let construction = &vocabulary.constructions()[0];
            assert_eq!(construction.result_type_id(), geometry.point);
            assert_eq!(construction.operand_type_ids(), &[TypeId::F64, TypeId::F64]);
            assert!(matches!(construction.kind(), NodeKind::ConstructStruct { .. }));
            let other_registry: TypeRegistry = TypeRegistry::new();
            let mut unknown: TypeId = TypeId::UNIT;
            for index in 0..32 {
                unknown = other_registry
                    .register_struct(StructDef::new(format!("Other{index}").as_str(), Vec::new()))
                    .unwrap();
            }
            let other: Vocabulary = vocabulary.clone().with_types(&registry, &[TypeId::F64, unknown]);
            assert!(other.constructions().is_empty());
        }

        #[test]
        fn test_variables_that_the_candidate_binds_are_terminals_where_they_are_visible() {
            let (registry, geometry): (TypeRegistry, Geometry) = Geometry::registry();
            let vocabulary: Vocabulary = vocabulary(&geometry, &registry)
                .allow_operators([])
                .allow_terminals([VariableName::new("x")])
                .unwrap()
                .with_constants(None);
            let mut scope: Scope = vocabulary.root_scope();
            scope.extend(vec![
                Binding::new("local", TypeId::CHAR),
                Binding::new("x", TypeId::CHAR),
            ]);
            let generator: Generator = Generator::new(&vocabulary, &scope);
            let mut random: RandomSource = RandomSource::new(45);
            // The local `Char` is usable, and the parameter `x` is hidden by the `Char` of that name.
            let local: AstBuffer = generator
                .generate(TypeId::CHAR, 1, GrowthMethod::Grow, &mut random)
                .unwrap();
            assert!(kinds_of(&local)
                .iter()
                .all(|kind: &NodeKind| matches!(kind, NodeKind::Variable(_))));
            assert!(generator
                .generate(TypeId::F64, 1, GrowthMethod::Grow, &mut random)
                .is_err());
        }
    }

    mod calls {
        use super::{Generator, GrowthMethod};
        use crate::random_source::RandomSource;
        use crate::test_support::Candidates;
        use crate::vocabulary::Vocabulary;
        use carbide_ast::{
            AstBuffer, BinaryOperator, Callee, ChildCount, FunctionDefinition, FunctionName, FunctionReference,
            HostFunctionDefinition, Module, NodeKind, NodeSpec, Operator, ParameterDefinition,
        };
        use carbide_types::{TypeId, TypeRegistry};

        fn parameter() -> ParameterDefinition {
            ParameterDefinition::new("a", TypeId::F64)
        }

        /// `(function double ((a Float64)) Float64 (+ a a))`
        fn double() -> FunctionDefinition {
            let body: AstBuffer = Candidates::tree(vec![
                NodeSpec::variable("a", TypeId::F64),
                NodeSpec::variable("a", TypeId::F64),
                NodeSpec::operator_call(Operator::Binary(BinaryOperator::Add), TypeId::F64),
            ]);
            FunctionDefinition::new("double", vec![parameter()], TypeId::F64, body)
        }

        /// A function whose body is one call, or `map`, of `callee`.
        fn calling(name: &str, callee: &str) -> FunctionDefinition {
            let body: AstBuffer = Candidates::tree(vec![
                NodeSpec::variable("a", TypeId::F64),
                NodeSpec::function_call(callee, TypeId::F64, ChildCount::ONE),
            ]);
            FunctionDefinition::new(name, vec![parameter()], TypeId::F64, body)
        }

        fn halve() -> HostFunctionDefinition {
            HostFunctionDefinition::new("halve", vec![parameter()], TypeId::F64)
        }

        fn target() -> FunctionDefinition {
            let body: AstBuffer = Candidates::single(NodeSpec::variable("a", TypeId::F64));
            FunctionDefinition::new("target", vec![parameter()], TypeId::F64, body)
        }

        fn module(functions: Vec<FunctionDefinition>) -> Module {
            Module::new(TypeRegistry::new(), Vec::new(), functions).with_host_functions(vec![halve()])
        }

        fn names(vocabulary: &Vocabulary) -> Vec<String> {
            vocabulary
                .calls()
                .iter()
                .map(|call: &crate::vocabulary::Construction| match call.kind() {
                    NodeKind::Call {
                        callee: Callee::Function(name) | Callee::Host(name),
                    } => name.as_str().to_owned(),
                    other => panic!("not a call: {other:?}"),
                })
                .collect()
        }

        #[test]
        fn test_the_functions_of_the_module_and_its_host_functions_are_built_and_run() {
            let functions: Vec<FunctionDefinition> = vec![double(), target()];
            let vocabulary: Vocabulary = Vocabulary::new(vec![parameter()])
                .with_functions_of(&module(functions), "target")
                .allow_operators([])
                .with_constants(None);
            assert_eq!(names(&vocabulary), vec!["double", "halve"]);
            assert_eq!(vocabulary.calls()[0].operand_type_ids(), &[TypeId::F64]);
            let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
            let mut random: RandomSource = RandomSource::new(47);
            let mut seen: Vec<String> = Vec::new();
            for _ in 0..60 {
                let tree: AstBuffer = generator
                    .generate(TypeId::F64, 4, GrowthMethod::Grow, &mut random)
                    .unwrap();
                for node in tree.tree_preorder() {
                    if let NodeKind::Call {
                        callee: Callee::Function(name) | Callee::Host(name),
                    } = node.kind()
                    {
                        if !seen.contains(&name.as_str().to_owned()) {
                            seen.push(name.as_str().to_owned());
                        }
                    }
                }
                Candidates::assert_runs_with_functions(&tree, &[parameter()], vec![double()], vec![halve()]);
            }
            seen.sort();
            assert_eq!(seen, vec!["double", "halve"]);
        }

        #[test]
        fn test_functions_that_could_call_the_target_are_left_out() {
            // `uses` calls the target, `uses_uses` calls `uses`: a candidate that called either would be recursive.
            let functions: Vec<FunctionDefinition> = vec![
                double(),
                calling("uses", "target"),
                calling("uses_uses", "uses"),
                calling("uses_double", "double"),
                target(),
            ];
            let vocabulary: Vocabulary =
                Vocabulary::new(vec![parameter()]).with_functions_of(&module(functions), "target");
            assert_eq!(names(&vocabulary), vec!["double", "uses_double", "halve"]);
        }

        #[test]
        fn test_map_and_fold_count_as_uses_of_the_target() {
            let mapping: FunctionDefinition = FunctionDefinition::new(
                "mapping",
                vec![parameter()],
                TypeId::F64,
                Candidates::tree(vec![
                    NodeSpec::variable("a", TypeId::F64),
                    NodeSpec::map(FunctionReference::Defined(FunctionName::new("target")), TypeId::F64),
                ]),
            );
            let folding: FunctionDefinition = FunctionDefinition::new(
                "folding",
                vec![parameter()],
                TypeId::F64,
                Candidates::tree(vec![
                    NodeSpec::variable("a", TypeId::F64),
                    NodeSpec::variable("a", TypeId::F64),
                    NodeSpec::fold(FunctionReference::Defined(FunctionName::new("target")), TypeId::F64),
                ]),
            );
            let vocabulary: Vocabulary = Vocabulary::new(vec![parameter()])
                .with_functions_of(&module(vec![mapping, folding, target()]), "target");
            assert_eq!(names(&vocabulary), vec!["halve"]);
        }

        #[test]
        fn test_a_module_without_functions_adds_no_calls() {
            let vocabulary: Vocabulary = Vocabulary::new(vec![parameter()])
                .with_functions_of(&Module::new(TypeRegistry::new(), Vec::new(), Vec::new()), "target");
            assert!(vocabulary.calls().is_empty());
        }
    }
}

use crate::error::GpError;
use crate::generator::{Generator, GrowthMethod};
use crate::random_source::RandomSource;
use crate::scope::Scope;
use crate::tree::Tree;
use crate::vocabulary::Vocabulary;
use carbide_ast::{AstBuffer, LiteralValue, NodeKind, NodeRef};

/// The literal of an integer type of at most 64 bits that holds `$value + $step`, or the nearest number that the type
/// holds.
macro_rules! step_integer {
    ($variant:ident, $type:ty, $value:expr, $step:expr) => {
        LiteralValue::$variant(
            i128::from($value)
                .saturating_add($step)
                .clamp(i128::from(<$type>::MIN), i128::from(<$type>::MAX)) as $type,
        )
    };
}

/// How candidates are mutated.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MutationConfig {
    constant_probability: f64,
    deviation: f64,
    replacement_height: usize,
}

impl Default for MutationConfig {
    fn default() -> Self {
        Self {
            constant_probability: 0.3,
            deviation: 1.0,
            replacement_height: 3,
        }
    }
}

impl MutationConfig {
    /// `constant_probability` is the chance that a mutation perturbs a numeric constant (when the candidate has one)
    /// instead of replacing a subtree. The noise added to a constant has the standard `deviation`. A replacement
    /// subtree is at most `replacement_height` levels high.
    pub fn new(constant_probability: f64, deviation: f64, replacement_height: usize) -> Result<Self, GpError> {
        if !(0.0..=1.0).contains(&constant_probability) {
            return Err(GpError::InvalidProbability(constant_probability));
        }
        if !deviation.is_finite() || deviation < 0.0 {
            return Err(GpError::InvalidDeviation(deviation));
        }
        if replacement_height == 0 {
            return Err(GpError::InvalidReplacementHeight);
        }
        Ok(Self {
            constant_probability,
            deviation,
            replacement_height,
        })
    }

    #[must_use]
    pub fn constant_probability(self) -> f64 {
        self.constant_probability
    }

    #[must_use]
    pub fn deviation(self) -> f64 {
        self.deviation
    }

    #[must_use]
    pub fn replacement_height(self) -> usize {
        self.replacement_height
    }
}

/// Mutates candidates by replacing a subtree with a new random one of the same `TypeId`, or by adding Gaussian
/// noise to a numeric constant. The result is always valid, and the new subtrees use only what the vocabulary allows.
#[derive(Debug, Clone)]
pub struct Mutator<'vocabulary> {
    vocabulary: &'vocabulary Vocabulary,
    config: MutationConfig,
}

impl<'vocabulary> Mutator<'vocabulary> {
    #[must_use]
    pub fn new(vocabulary: &'vocabulary Vocabulary, config: MutationConfig) -> Self {
        Self { vocabulary, config }
    }

    /// A mutated copy of the candidate: with the configured probability a perturbed constant, otherwise (or when the
    /// candidate has no numeric constant) a replaced subtree.
    pub fn mutate(&self, candidate: &AstBuffer, random: &mut RandomSource) -> Result<AstBuffer, GpError> {
        if random.chance(self.config.constant_probability) {
            if let Some(perturbed) = self.perturb_constant(candidate, random)? {
                return Ok(perturbed);
            }
        }
        self.replace_subtree(candidate, random)
    }

    /// A copy of the candidate in which a random subtree is replaced by a newly generated one of the same type.
    /// Subtrees that the vocabulary cannot build are skipped.
    pub fn replace_subtree(&self, candidate: &AstBuffer, random: &mut RandomSource) -> Result<AstBuffer, GpError> {
        let root_scope: Scope = self.vocabulary.root_scope();
        for (target, type_id) in random.shuffled(Tree::typed_nodes(candidate)) {
            let scope: Scope = Tree::scope_at(candidate, target, &root_scope)
                .expect("every node of a tree is reachable from its root");
            let generator: Generator = Generator::new(self.vocabulary, &scope);
            let Ok(replacement) =
                generator.generate(type_id, self.config.replacement_height, GrowthMethod::Grow, random)
            else {
                continue;
            };
            return Ok(candidate.with_subtree_replaced(target, &replacement)?);
        }
        Err(GpError::NoReplaceableSubtree)
    }

    /// A copy of the candidate in which a random integer or float constant has Gaussian noise added to it, or `None`
    /// if there is no such constant. Integers are rounded and stay within their type.
    pub fn perturb_constant(
        &self,
        candidate: &AstBuffer,
        random: &mut RandomSource,
    ) -> Result<Option<AstBuffer>, GpError> {
        let constants: Vec<(NodeRef<'_>, &LiteralValue)> = Self::numeric_constants(candidate);
        let Some((chosen, literal)) = random.choose(&constants) else {
            return Ok(None);
        };
        let noise: f64 = random.gaussian(self.config.deviation);
        Ok(Some(
            candidate.with_literal_replaced(*chosen, Self::perturbed(literal, noise))?,
        ))
    }

    /// The integer and float constants of the buffer.
    fn numeric_constants(buffer: &AstBuffer) -> Vec<(NodeRef<'_>, &LiteralValue)> {
        let mut constants: Vec<(NodeRef<'_>, &LiteralValue)> = Vec::new();
        for node in buffer.node_refs() {
            if let NodeKind::Literal(literal) = node.kind() {
                if LiteralValue::zero(literal.type_id()).is_some() {
                    constants.push((node, literal));
                }
            }
        }
        constants
    }

    /// The literal with `noise` added. A float that would stop being finite stays as it was, and an integer stops at
    /// the bounds of its type.
    fn perturbed(literal: &LiteralValue, noise: f64) -> LiteralValue {
        let step: i128 = noise.round() as i128;
        match literal {
            LiteralValue::F32(value) => {
                let moved: f32 = (f64::from(*value) + noise) as f32;
                LiteralValue::F32(if moved.is_finite() { moved } else { *value })
            }
            LiteralValue::F64(value) => {
                let moved: f64 = value + noise;
                LiteralValue::F64(if moved.is_finite() { moved } else { *value })
            }
            LiteralValue::I8(value) => step_integer!(I8, i8, *value, step),
            LiteralValue::I16(value) => step_integer!(I16, i16, *value, step),
            LiteralValue::I32(value) => step_integer!(I32, i32, *value, step),
            LiteralValue::I64(value) => step_integer!(I64, i64, *value, step),
            LiteralValue::U8(value) => step_integer!(U8, u8, *value, step),
            LiteralValue::U16(value) => step_integer!(U16, u16, *value, step),
            LiteralValue::U32(value) => step_integer!(U32, u32, *value, step),
            LiteralValue::U64(value) => step_integer!(U64, u64, *value, step),
            LiteralValue::I128(value) => LiteralValue::I128(value.saturating_add(step)),
            LiteralValue::U128(value) => LiteralValue::U128(if step >= 0 {
                value.saturating_add(step.unsigned_abs())
            } else {
                value.saturating_sub(step.unsigned_abs())
            }),
            other => other.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MutationConfig, Mutator};
    use crate::error::GpError;
    use crate::generator::{Generator, GrowthMethod};
    use crate::random_source::RandomSource;
    use crate::test_support::Candidates;
    use crate::vocabulary::Vocabulary;
    use carbide_ast::{
        AstBuffer, BinaryOperator, Callee, LiteralValue, NodeKind, NodeRef, NodeSpec, Operator, ParameterDefinition,
        UnaryOperator,
    };
    use carbide_types::TypeId;

    fn vocabulary() -> Vocabulary {
        Vocabulary::new(vec![
            ParameterDefinition::new("x", TypeId::F64),
            ParameterDefinition::new("count", TypeId::I32),
        ])
    }

    fn literal_tree(literals: Vec<LiteralValue>) -> AstBuffer {
        let type_id: TypeId = literals[0].type_id();
        let mut nodes: Vec<NodeSpec> = literals.into_iter().map(NodeSpec::literal).collect();
        // The first two literals are the operands of the first sum, and every further literal is added to the sum
        // before it. In post-order that is: literal, literal, sum, literal, sum, ...
        let mut ordered: Vec<NodeSpec> = Vec::new();
        for (index, literal) in nodes.drain(..).enumerate() {
            ordered.push(literal);
            if index >= 1 {
                ordered.push(NodeSpec::operator_call(Operator::Binary(BinaryOperator::Add), type_id));
            }
        }
        Candidates::tree(ordered)
    }

    /// The literals of the tree in preorder.
    fn constants_of(tree: &AstBuffer) -> Vec<LiteralValue> {
        tree.tree_preorder()
            .filter_map(|node: NodeRef<'_>| match node.kind() {
                NodeKind::Literal(literal) => Some(literal.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn test_the_configuration_is_validated() {
        let config: MutationConfig = MutationConfig::new(0.25, 2.0, 4).unwrap();
        assert_eq!(config.constant_probability(), 0.25);
        assert_eq!(config.deviation(), 2.0);
        assert_eq!(config.replacement_height(), 4);
        assert!(MutationConfig::new(0.0, 0.0, 1).is_ok());
        assert!(MutationConfig::new(1.0, 0.0, 1).is_ok());
        assert_eq!(MutationConfig::new(1.5, 1.0, 3), Err(GpError::InvalidProbability(1.5)));
        assert!(matches!(
            MutationConfig::new(f64::NAN, 1.0, 3),
            Err(GpError::InvalidProbability(_))
        ));
        assert_eq!(MutationConfig::new(0.5, -1.0, 3), Err(GpError::InvalidDeviation(-1.0)));
        assert!(matches!(
            MutationConfig::new(0.5, f64::INFINITY, 3),
            Err(GpError::InvalidDeviation(_))
        ));
        assert_eq!(MutationConfig::new(0.5, 1.0, 0), Err(GpError::InvalidReplacementHeight));
        assert_eq!(MutationConfig::default().replacement_height(), 3);
    }

    #[test]
    fn test_every_mutant_is_valid() {
        let vocabulary: Vocabulary = vocabulary();
        let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
        let mutator: Mutator<'_> = Mutator::new(&vocabulary, MutationConfig::default());
        let mut random: RandomSource = RandomSource::new(31);
        for type_id in [TypeId::F64, TypeId::I32, TypeId::BOOL] {
            for _ in 0..100 {
                let parent: AstBuffer = generator.generate(type_id, 5, GrowthMethod::Grow, &mut random).unwrap();
                let mutant: AstBuffer = mutator.mutate(&parent, &mut random).unwrap();
                Candidates::assert_runs_as(&mutant, vocabulary.parameters(), type_id);
            }
        }
    }

    #[test]
    fn test_replacing_a_subtree_keeps_the_rest_and_the_parent_unchanged() {
        let vocabulary: Vocabulary = vocabulary();
        let mutator: Mutator<'_> = Mutator::new(&vocabulary, MutationConfig::default());
        let parent: AstBuffer = literal_tree(vec![
            LiteralValue::F64(1.0),
            LiteralValue::F64(2.0),
            LiteralValue::F64(3.0),
        ]);
        let before: AstBuffer = parent.clone();
        let mut random: RandomSource = RandomSource::new(32);
        let mut changed: bool = false;
        for _ in 0..20 {
            let mutant: AstBuffer = mutator.replace_subtree(&parent, &mut random).unwrap();
            assert_eq!(mutant.root().type_id(), TypeId::F64);
            changed |= mutant != parent;
        }
        assert_eq!(parent, before);
        assert!(changed);
    }

    #[test]
    fn test_replacement_respects_the_whitelists() {
        let vocabulary: Vocabulary = Vocabulary::new(vec![
            ParameterDefinition::new("in0", TypeId::BOOL),
            ParameterDefinition::new("in1", TypeId::BOOL),
        ])
        .allow_operators([
            Operator::Binary(BinaryOperator::And),
            Operator::Unary(UnaryOperator::Not),
        ])
        .allow_terminals([carbide_ast::VariableName::new("in0")])
        .unwrap()
        .with_constants(None);
        let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
        let mutator: Mutator<'_> = Mutator::new(&vocabulary, MutationConfig::new(0.0, 1.0, 4).unwrap());
        let mut random: RandomSource = RandomSource::new(33);
        let mut parent: AstBuffer = generator
            .generate(TypeId::BOOL, 3, GrowthMethod::Full, &mut random)
            .unwrap();
        for _ in 0..200 {
            parent = mutator.mutate(&parent, &mut random).unwrap();
            for node in parent.tree_preorder() {
                let allowed_operator: bool = matches!(
                    node.kind(),
                    NodeKind::Call { callee: Callee::Operator(operator) } if vocabulary.operators().contains(operator)
                );
                let allowed_terminal: bool = matches!(node.kind(), NodeKind::Variable(name) if name.as_str() == "in0");
                assert!(allowed_operator || allowed_terminal, "{:?}", node.kind());
            }
        }
    }

    #[test]
    fn test_a_candidate_that_the_vocabulary_cannot_rebuild_has_no_replaceable_subtree() {
        let vocabulary: Vocabulary = Vocabulary::new(Vec::new()).allow_operators([]).with_constants(None);
        let mutator: Mutator<'_> = Mutator::new(&vocabulary, MutationConfig::default());
        let parent: AstBuffer = Candidates::single(NodeSpec::literal(LiteralValue::F64(1.0)));
        let mut random: RandomSource = RandomSource::new(34);
        assert_eq!(
            mutator.replace_subtree(&parent, &mut random),
            Err(GpError::NoReplaceableSubtree)
        );
        let never_perturbing: Mutator<'_> = Mutator::new(&vocabulary, MutationConfig::new(0.0, 1.0, 3).unwrap());
        assert_eq!(
            never_perturbing.mutate(&parent, &mut random),
            Err(GpError::NoReplaceableSubtree)
        );
    }

    #[test]
    fn test_perturbing_changes_exactly_one_constant_by_noise() {
        let vocabulary: Vocabulary = vocabulary();
        let mutator: Mutator<'_> = Mutator::new(&vocabulary, MutationConfig::new(1.0, 0.5, 3).unwrap());
        let parent: AstBuffer = literal_tree(vec![
            LiteralValue::F64(1.0),
            LiteralValue::F64(2.0),
            LiteralValue::F64(3.0),
        ]);
        let mut random: RandomSource = RandomSource::new(35);
        for _ in 0..20 {
            let mutant: AstBuffer = mutator.perturb_constant(&parent, &mut random).unwrap().unwrap();
            assert_eq!(mutant.node_count(), parent.node_count());
            let changed: usize = constants_of(&parent)
                .iter()
                .zip(constants_of(&mutant))
                .filter(|(before, after): &(&LiteralValue, LiteralValue)| *before != after)
                .count();
            assert_eq!(changed, 1);
        }
    }

    #[test]
    fn test_mutation_with_certainty_perturbs_a_constant_and_otherwise_replaces() {
        let vocabulary: Vocabulary = vocabulary();
        let always: Mutator<'_> = Mutator::new(&vocabulary, MutationConfig::new(1.0, 1.0, 3).unwrap());
        let parent: AstBuffer = literal_tree(vec![LiteralValue::F64(1.0), LiteralValue::F64(2.0)]);
        let mut random: RandomSource = RandomSource::new(36);
        for _ in 0..20 {
            let mutant: AstBuffer = always.mutate(&parent, &mut random).unwrap();
            assert_eq!(mutant.node_count(), parent.node_count());
        }
        let never: Mutator<'_> = Mutator::new(&vocabulary, MutationConfig::new(0.0, 1.0, 3).unwrap());
        let sizes: Vec<u32> = (0..40)
            .map(|_: i32| never.mutate(&parent, &mut random).unwrap().node_count())
            .collect();
        assert!(sizes.iter().any(|size: &u32| *size != parent.node_count()));
    }

    #[test]
    fn test_a_candidate_without_constants_cannot_be_perturbed_and_is_replaced_instead() {
        let vocabulary: Vocabulary = vocabulary();
        let mutator: Mutator<'_> = Mutator::new(&vocabulary, MutationConfig::new(1.0, 1.0, 3).unwrap());
        let parent: AstBuffer = Candidates::single(NodeSpec::variable("x", TypeId::F64));
        let mut random: RandomSource = RandomSource::new(37);
        assert_eq!(mutator.perturb_constant(&parent, &mut random), Ok(None));
        assert!(mutator.mutate(&parent, &mut random).is_ok());
        let boolean: AstBuffer = Candidates::single(NodeSpec::literal(LiteralValue::Bool(true)));
        assert_eq!(mutator.perturb_constant(&boolean, &mut random), Ok(None));
        let text: AstBuffer = Candidates::single(NodeSpec::literal(LiteralValue::Char('a')));
        assert_eq!(mutator.perturb_constant(&text, &mut random), Ok(None));
    }

    #[test]
    fn test_noise_is_gaussian_with_the_configured_deviation() {
        let vocabulary: Vocabulary = vocabulary();
        let mutator: Mutator<'_> = Mutator::new(&vocabulary, MutationConfig::new(1.0, 0.25, 3).unwrap());
        let parent: AstBuffer = Candidates::single(NodeSpec::literal(LiteralValue::F64(10.0)));
        let mut random: RandomSource = RandomSource::new(38);
        let count: usize = 4_000;
        let deltas: Vec<f64> = (0..count)
            .map(|_: usize| {
                let mutant: AstBuffer = mutator.perturb_constant(&parent, &mut random).unwrap().unwrap();
                let LiteralValue::F64(value) = constants_of(&mutant)[0] else {
                    unreachable!("the only node is a float constant");
                };
                value - 10.0
            })
            .collect();
        let mean: f64 = deltas.iter().sum::<f64>() / count as f64;
        let deviation: f64 =
            (deltas.iter().map(|delta: &f64| (delta - mean).powi(2)).sum::<f64>() / count as f64).sqrt();
        assert!(mean.abs() < 0.03, "mean {mean}");
        assert!((deviation - 0.25).abs() < 0.03, "deviation {deviation}");
    }

    #[test]
    fn test_perturbed_literals_of_every_type() {
        let noise: f64 = 2.4;
        let cases: Vec<(LiteralValue, LiteralValue)> = vec![
            (LiteralValue::F32(1.0), LiteralValue::F32(3.4)),
            (LiteralValue::F64(1.0), LiteralValue::F64(3.4)),
            (LiteralValue::I8(1), LiteralValue::I8(3)),
            (LiteralValue::I16(1), LiteralValue::I16(3)),
            (LiteralValue::I32(1), LiteralValue::I32(3)),
            (LiteralValue::I64(1), LiteralValue::I64(3)),
            (LiteralValue::I128(1), LiteralValue::I128(3)),
            (LiteralValue::U8(1), LiteralValue::U8(3)),
            (LiteralValue::U16(1), LiteralValue::U16(3)),
            (LiteralValue::U32(1), LiteralValue::U32(3)),
            (LiteralValue::U64(1), LiteralValue::U64(3)),
            (LiteralValue::U128(1), LiteralValue::U128(3)),
            (LiteralValue::Bool(true), LiteralValue::Bool(true)),
        ];
        for (before, expected) in cases {
            let after: LiteralValue = Mutator::perturbed(&before, noise);
            match (&after, &expected) {
                (LiteralValue::F32(found), LiteralValue::F32(wanted)) => assert!((found - wanted).abs() < 1e-5),
                (LiteralValue::F64(found), LiteralValue::F64(wanted)) => assert!((found - wanted).abs() < 1e-9),
                _ => assert_eq!(after, expected),
            }
        }
    }

    #[test]
    fn test_integers_stop_at_the_bounds_of_their_type_and_floats_stay_finite() {
        assert_eq!(Mutator::perturbed(&LiteralValue::U8(1), -5.0), LiteralValue::U8(0));
        assert_eq!(Mutator::perturbed(&LiteralValue::U8(254), 5.0), LiteralValue::U8(255));
        assert_eq!(
            Mutator::perturbed(&LiteralValue::I8(-127), -5.0),
            LiteralValue::I8(i8::MIN)
        );
        assert_eq!(
            Mutator::perturbed(&LiteralValue::I64(i64::MAX), 1e30),
            LiteralValue::I64(i64::MAX)
        );
        assert_eq!(Mutator::perturbed(&LiteralValue::U64(3), -1e30), LiteralValue::U64(0));
        assert_eq!(
            Mutator::perturbed(&LiteralValue::I128(i128::MAX), 5.0),
            LiteralValue::I128(i128::MAX)
        );
        assert_eq!(Mutator::perturbed(&LiteralValue::U128(2), -5.0), LiteralValue::U128(0));
        assert_eq!(
            Mutator::perturbed(&LiteralValue::U128(u128::MAX), 5.0),
            LiteralValue::U128(u128::MAX)
        );
        assert_eq!(
            Mutator::perturbed(&LiteralValue::F64(1.0), f64::INFINITY),
            LiteralValue::F64(1.0)
        );
        assert_eq!(
            Mutator::perturbed(&LiteralValue::F32(1.0), 1e300),
            LiteralValue::F32(1.0)
        );
    }
}

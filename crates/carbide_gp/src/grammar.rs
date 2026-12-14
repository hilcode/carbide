use crate::constants::ConstantRanges;
use crate::scope::Scope;
use crate::vocabulary::Vocabulary;
use carbide_ast::{BinaryOperator, NodeKind, Operator, ParameterDefinition, UnaryOperator, VariableName};
use carbide_types::{PrimitiveType, TypeId};
use smallvec::{smallvec, SmallVec};
use std::collections::HashMap;

/// One way to build an expression of some type.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Production {
    Variable(VariableName),
    Constant,
    Operator {
        operator: Operator,
        operand_type_ids: SmallVec<[TypeId; 2]>,
    },
    /// A node of the given kind whose children have the given types: a struct, enum, or new-type construction, an
    /// empty collection, or a field access.
    Node {
        kind: NodeKind,
        operand_type_ids: SmallVec<[TypeId; 2]>,
    },
    /// `if` of a `Bool` condition and two branches of the type.
    Conditional,
}

impl Production {
    /// The types of the operands, which are the children of the node.
    pub(crate) fn operand_type_ids(&self, result_type_id: TypeId) -> SmallVec<[TypeId; 2]> {
        match self {
            Self::Variable(_) | Self::Constant => SmallVec::new(),
            Self::Operator { operand_type_ids, .. } | Self::Node { operand_type_ids, .. } => operand_type_ids.clone(),
            Self::Conditional => smallvec![TypeId::BOOL, result_type_id, result_type_id],
        }
    }
}

/// What a vocabulary can build at one place in an expression: for each type, the ways to build it, and the height of
/// the smallest tree that builds it.
#[derive(Debug, Clone)]
pub(crate) struct Grammar {
    productions: HashMap<TypeId, Vec<Production>>,
    heights: HashMap<TypeId, usize>,
}

impl Grammar {
    /// The grammar of `vocabulary` at a place where `scope` is visible. A terminal is only usable if the scope
    /// resolves its name to the type of the parameter, since a local variable may hide it.
    pub(crate) fn new(vocabulary: &Vocabulary, scope: &Scope) -> Self {
        let mut productions: HashMap<TypeId, Vec<Production>> = HashMap::new();
        Self::add_terminals(vocabulary, scope, &mut productions);
        Self::add_operators(vocabulary, &mut productions);
        Self::add_constructions(vocabulary, &mut productions);
        if vocabulary.conditionals() {
            Self::add_conditionals(&mut productions);
        }
        let heights: HashMap<TypeId, usize> = Self::smallest_heights(&productions);
        for (type_id, type_productions) in &mut productions {
            type_productions.retain(|production: &Production| {
                production
                    .operand_type_ids(*type_id)
                    .iter()
                    .all(|operand_type_id: &TypeId| heights.contains_key(operand_type_id))
            });
        }
        Self { productions, heights }
    }

    /// The height of the smallest tree of this type, or `None` if the vocabulary cannot build the type.
    pub(crate) fn smallest_height(&self, type_id: TypeId) -> Option<usize> {
        self.heights.get(&type_id).copied()
    }

    /// The ways to build the type in a tree of at most `height` levels.
    pub(crate) fn productions_within(&self, type_id: TypeId, height: usize) -> Vec<&Production> {
        let Some(type_productions) = self.productions.get(&type_id) else {
            return Vec::new();
        };
        type_productions
            .iter()
            .filter(|production: &&Production| {
                self.height_of(production, type_id)
                    .is_some_and(|needed: usize| needed <= height)
            })
            .collect()
    }

    fn height_of(&self, production: &Production, type_id: TypeId) -> Option<usize> {
        Self::production_height(&self.heights, production, type_id)
    }

    fn production_height(heights: &HashMap<TypeId, usize>, production: &Production, type_id: TypeId) -> Option<usize> {
        let operand_type_ids: SmallVec<[TypeId; 2]> = production.operand_type_ids(type_id);
        let mut tallest_operand: usize = 0;
        for operand_type_id in operand_type_ids {
            tallest_operand = tallest_operand.max(*heights.get(&operand_type_id)?);
        }
        Some(1 + tallest_operand)
    }

    /// Every variable that is visible at the place and not hidden by a later one of the same name is a terminal. A
    /// parameter is one only if the vocabulary allows it; variables that the candidate itself binds (with `let` or in
    /// a pattern) always are.
    fn add_terminals(vocabulary: &Vocabulary, scope: &Scope, productions: &mut HashMap<TypeId, Vec<Production>>) {
        for binding in scope.bindings() {
            let visible: bool = scope.resolve(binding.name()) == Some(binding.type_id());
            let is_parameter: bool = vocabulary
                .parameters()
                .iter()
                .any(|parameter: &ParameterDefinition| parameter.name() == binding.name());
            let allowed: bool = !is_parameter || vocabulary.terminals().contains(binding.name());
            let production: Production = Production::Variable(binding.name().clone());
            let type_productions: &mut Vec<Production> = productions.entry(binding.type_id()).or_default();
            if visible && allowed && !type_productions.contains(&production) {
                type_productions.push(production);
            }
        }
        if vocabulary.constants().is_some() {
            for primitive in PrimitiveType::ALL {
                if ConstantRanges::covers(primitive.type_id()) {
                    productions
                        .entry(primitive.type_id())
                        .or_default()
                        .push(Production::Constant);
                }
            }
        }
    }

    fn add_operators(vocabulary: &Vocabulary, productions: &mut HashMap<TypeId, Vec<Production>>) {
        for operator in vocabulary.operators() {
            for (result_type_id, operand_type_ids) in Self::signatures(*operator) {
                productions
                    .entry(result_type_id)
                    .or_default()
                    .push(Production::Operator {
                        operator: *operator,
                        operand_type_ids,
                    });
            }
        }
    }

    fn add_constructions(vocabulary: &Vocabulary, productions: &mut HashMap<TypeId, Vec<Production>>) {
        for construction in vocabulary.constructions().iter().chain(vocabulary.calls()) {
            productions
                .entry(construction.result_type_id())
                .or_default()
                .push(Production::Node {
                    kind: construction.kind().clone(),
                    operand_type_ids: construction.operand_type_ids().iter().copied().collect(),
                });
        }
    }

    /// A conditional can produce every type that anything else produces.
    fn add_conditionals(productions: &mut HashMap<TypeId, Vec<Production>>) {
        let produced: Vec<TypeId> = productions.keys().copied().collect();
        for type_id in produced.into_iter().chain([TypeId::BOOL]) {
            let type_productions: &mut Vec<Production> = productions.entry(type_id).or_default();
            if !type_productions.contains(&Production::Conditional) {
                type_productions.push(Production::Conditional);
            }
        }
    }

    /// Every result type of the operator with the types of the operands that give it. This is the typing of the
    /// operators in the checker, spelled out per type.
    fn signatures(operator: Operator) -> Vec<(TypeId, SmallVec<[TypeId; 2]>)> {
        let mut signatures: Vec<(TypeId, SmallVec<[TypeId; 2]>)> = Vec::new();
        for primitive in PrimitiveType::ALL {
            let type_id: TypeId = primitive.type_id();
            let same_pair: SmallVec<[TypeId; 2]> = smallvec![type_id, type_id];
            match operator {
                Operator::Unary(UnaryOperator::SquareRoot) if primitive.is_float() => {
                    signatures.push((type_id, smallvec![type_id]));
                }
                Operator::Unary(UnaryOperator::Not) if primitive == PrimitiveType::Bool => {
                    signatures.push((TypeId::BOOL, smallvec![TypeId::BOOL]));
                }
                Operator::Binary(
                    BinaryOperator::Add
                    | BinaryOperator::Subtract
                    | BinaryOperator::Multiply
                    | BinaryOperator::Divide
                    | BinaryOperator::Remainder,
                ) if primitive.is_numeric() => signatures.push((type_id, same_pair)),
                Operator::Binary(
                    BinaryOperator::LessThan
                    | BinaryOperator::LessThanOrEqual
                    | BinaryOperator::GreaterThan
                    | BinaryOperator::GreaterThanOrEqual,
                ) if primitive.is_numeric() || primitive == PrimitiveType::Char => {
                    signatures.push((TypeId::BOOL, same_pair));
                }
                Operator::Binary(BinaryOperator::Equal | BinaryOperator::NotEqual) => {
                    signatures.push((TypeId::BOOL, same_pair));
                }
                Operator::Binary(BinaryOperator::And | BinaryOperator::Or | BinaryOperator::Xor)
                    if primitive == PrimitiveType::Bool =>
                {
                    signatures.push((TypeId::BOOL, same_pair));
                }
                _ => {}
            }
        }
        signatures
    }

    /// The height of the smallest tree of each type that can be built at all, found by repeating until no type gets
    /// a smaller tree.
    fn smallest_heights(productions: &HashMap<TypeId, Vec<Production>>) -> HashMap<TypeId, usize> {
        let mut heights: HashMap<TypeId, usize> = HashMap::new();
        loop {
            let mut changed: bool = false;
            for (type_id, type_productions) in productions {
                for production in type_productions {
                    let Some(height) = Self::production_height(&heights, production, *type_id) else {
                        continue;
                    };
                    if heights.get(type_id).is_none_or(|known: &usize| height < *known) {
                        heights.insert(*type_id, height);
                        changed = true;
                    }
                }
            }
            if !changed {
                return heights;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Grammar, Production};
    use crate::scope::{Binding, Scope};
    use crate::vocabulary::Vocabulary;
    use carbide_ast::{BinaryOperator, Operator, ParameterDefinition, UnaryOperator, VariableName};
    use carbide_types::TypeId;
    use smallvec::smallvec;

    fn booleans() -> Vec<ParameterDefinition> {
        vec![
            ParameterDefinition::new("in0", TypeId::BOOL),
            ParameterDefinition::new("in1", TypeId::BOOL),
        ]
    }

    fn grammar(vocabulary: &Vocabulary) -> Grammar {
        Grammar::new(vocabulary, &vocabulary.root_scope())
    }

    fn operators_of(grammar: &Grammar, type_id: TypeId, height: usize) -> Vec<Operator> {
        grammar
            .productions_within(type_id, height)
            .into_iter()
            .filter_map(|production: &Production| match production {
                Production::Operator { operator, .. } => Some(*operator),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn test_a_boolean_domain_builds_only_from_its_operators_and_terminals() {
        let vocabulary: Vocabulary = Vocabulary::new(booleans())
            .allow_operators([
                Operator::Binary(BinaryOperator::And),
                Operator::Binary(BinaryOperator::Or),
                Operator::Binary(BinaryOperator::Xor),
                Operator::Unary(UnaryOperator::Not),
            ])
            .with_constants(None);
        let grammar: Grammar = grammar(&vocabulary);
        assert_eq!(grammar.smallest_height(TypeId::BOOL), Some(1));
        assert_eq!(grammar.smallest_height(TypeId::F64), None);
        assert_eq!(operators_of(&grammar, TypeId::BOOL, 1), Vec::<Operator>::new());
        assert_eq!(operators_of(&grammar, TypeId::BOOL, 2).len(), 4);
        assert_eq!(grammar.productions_within(TypeId::BOOL, 1).len(), 2);
        assert!(grammar.productions_within(TypeId::F64, 9).is_empty());
        assert!(!grammar
            .productions_within(TypeId::BOOL, 9)
            .contains(&&Production::Conditional));
    }

    #[test]
    fn test_comparisons_make_booleans_from_numbers() {
        let vocabulary: Vocabulary = Vocabulary::new(vec![ParameterDefinition::new("x", TypeId::F64)])
            .allow_operators([Operator::Binary(BinaryOperator::LessThan)])
            .with_constants(None);
        let grammar: Grammar = grammar(&vocabulary);
        assert_eq!(grammar.smallest_height(TypeId::F64), Some(1));
        assert_eq!(grammar.smallest_height(TypeId::BOOL), Some(2));
        assert!(grammar.productions_within(TypeId::BOOL, 1).is_empty());
        assert_eq!(
            operators_of(&grammar, TypeId::BOOL, 2),
            vec![Operator::Binary(BinaryOperator::LessThan)]
        );
    }

    #[test]
    fn test_conditionals_need_a_boolean_and_cover_every_buildable_type() {
        let vocabulary: Vocabulary = Vocabulary::new(vec![ParameterDefinition::new("x", TypeId::CHAR)])
            .allow_operators([])
            .with_conditionals(true)
            .with_constants(None);
        let grammar: Grammar = grammar(&vocabulary);
        // Nothing builds a `Bool`, so a conditional cannot be built either.
        assert_eq!(grammar.smallest_height(TypeId::BOOL), None);
        assert_eq!(grammar.smallest_height(TypeId::CHAR), Some(1));
        assert_eq!(grammar.productions_within(TypeId::CHAR, 9).len(), 1);
        let with_constants: Vocabulary = Vocabulary::new(vec![ParameterDefinition::new("x", TypeId::CHAR)])
            .allow_operators([])
            .with_conditionals(true);
        let grammar: Grammar = self::grammar(&with_constants);
        assert_eq!(grammar.smallest_height(TypeId::BOOL), Some(1));
        assert_eq!(grammar.smallest_height(TypeId::CHAR), Some(1));
        assert_eq!(grammar.productions_within(TypeId::CHAR, 1).len(), 1);
        assert_eq!(grammar.productions_within(TypeId::CHAR, 2).len(), 2);
        assert_eq!(grammar.smallest_height(TypeId::STRING), None);
    }

    #[test]
    fn test_a_local_variable_hides_a_terminal_of_the_same_name() {
        let vocabulary: Vocabulary = Vocabulary::new(vec![ParameterDefinition::new("x", TypeId::F64)])
            .allow_operators([])
            .with_constants(None);
        let hidden: Scope = Scope::new(vec![Binding::new("x", TypeId::F64), Binding::new("x", TypeId::I32)]);
        assert_eq!(Grammar::new(&vocabulary, &hidden).smallest_height(TypeId::F64), None);
        let visible: Scope = Scope::new(vec![Binding::new("x", TypeId::F64), Binding::new("y", TypeId::I32)]);
        let grammar: Grammar = Grammar::new(&vocabulary, &visible);
        assert_eq!(
            grammar.productions_within(TypeId::F64, 1),
            vec![&Production::Variable(VariableName::new("x"))]
        );
    }

    #[test]
    fn test_terminals_that_are_not_allowed_are_not_built() {
        let vocabulary: Vocabulary = Vocabulary::new(booleans())
            .allow_terminals([VariableName::new("in0")])
            .unwrap()
            .allow_operators([])
            .with_constants(None);
        let grammar: Grammar = grammar(&vocabulary);
        assert_eq!(
            grammar.productions_within(TypeId::BOOL, 1),
            vec![&Production::Variable(VariableName::new("in0"))]
        );
    }

    #[test]
    fn test_the_typing_of_every_operator_matches_the_checker() {
        let vocabulary: Vocabulary = Vocabulary::new(vec![
            ParameterDefinition::new("a", TypeId::I8),
            ParameterDefinition::new("f", TypeId::F32),
            ParameterDefinition::new("c", TypeId::CHAR),
            ParameterDefinition::new("s", TypeId::STRING),
        ])
        .with_conditionals(false)
        .with_constants(None);
        let grammar: Grammar = grammar(&vocabulary);
        let sqrt: Operator = Operator::Unary(UnaryOperator::SquareRoot);
        let less: Operator = Operator::Binary(BinaryOperator::LessThan);
        let equal: Operator = Operator::Binary(BinaryOperator::Equal);
        let add: Operator = Operator::Binary(BinaryOperator::Add);
        assert!(operators_of(&grammar, TypeId::F32, 2).contains(&sqrt));
        assert!(!operators_of(&grammar, TypeId::I8, 2).contains(&sqrt));
        assert!(operators_of(&grammar, TypeId::I8, 2).contains(&add));
        assert!(!operators_of(&grammar, TypeId::CHAR, 2).contains(&add));
        assert!(operators_of(&grammar, TypeId::BOOL, 2).contains(&less));
        assert!(operators_of(&grammar, TypeId::BOOL, 2).contains(&equal));
        assert_eq!(grammar.smallest_height(TypeId::UNIT), None);
        // `<` has operand types of numbers and characters only, not strings.
        let less_operands: Vec<_> = grammar
            .productions_within(TypeId::BOOL, 2)
            .into_iter()
            .filter_map(|production: &Production| match production {
                Production::Operator {
                    operator,
                    operand_type_ids,
                } if *operator == less => Some(operand_type_ids[0]),
                _ => None,
            })
            .collect();
        assert!(less_operands.contains(&TypeId::CHAR));
        assert!(!less_operands.contains(&TypeId::STRING));
    }

    #[test]
    fn test_productions_report_their_operand_types() {
        let operator: Production = Production::Operator {
            operator: Operator::Binary(BinaryOperator::Add),
            operand_type_ids: smallvec![TypeId::F64, TypeId::F64],
        };
        assert_eq!(operator.operand_type_ids(TypeId::F64).len(), 2);
        assert!(Production::Constant.operand_type_ids(TypeId::F64).is_empty());
        assert!(Production::Variable(VariableName::new("x"))
            .operand_type_ids(TypeId::F64)
            .is_empty());
        assert_eq!(
            Production::Conditional.operand_type_ids(TypeId::I8).as_slice(),
            &[TypeId::BOOL, TypeId::I8, TypeId::I8]
        );
    }
}

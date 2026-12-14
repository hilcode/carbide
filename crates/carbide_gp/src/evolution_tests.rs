//! Whole-population behaviour of the pieces together: a small symbolic regression run.
use crate::crossover::Crossover;
use crate::gas::AdaptiveGas;
use crate::generator::Generator;
use crate::mutation::{MutationConfig, Mutator};
use crate::parsimony::Parsimony;
use crate::random_source::RandomSource;
use crate::test_support::Candidates;
use crate::vocabulary::Vocabulary;
use carbide_ast::{AstBuffer, LiteralValue, ParameterDefinition};
use carbide_types::TypeId;
use carbide_vm::{Gas, Value, VmError};

const POPULATION_SIZE: usize = 60;
const GENERATIONS: usize = 25;
const FAILURE_FITNESS: f64 = -1.0e9;

/// What one candidate scored in one generation.
struct Evaluation {
    raw_fitness: f64,
    gas_used: Gas,
    succeeded: bool,
}

/// What a run looked like at its end.
struct Outcome {
    mean_size: f64,
    gas_limits: Vec<Gas>,
    failures: usize,
}

fn parameters() -> Vec<ParameterDefinition> {
    vec![ParameterDefinition::new("x", TypeId::F64)]
}

/// Minus the squared error against `x * x + x` at a few points. Any `VmError` makes the candidate fail.
fn evaluate(candidate: &AstBuffer, gas_limit: Gas) -> Evaluation {
    let mut squared_error: f64 = 0.0;
    let mut gas_used: u64 = 0;
    for point in [-2.0, -1.0, 0.0, 0.5, 1.0, 2.0] {
        let (result, used): (Result<Value, VmError>, Gas) =
            Candidates::run_measured(candidate, &parameters(), &[LiteralValue::F64(point)], gas_limit);
        gas_used = gas_used.max(used.steps());
        match result {
            Ok(Value::Float(found)) if found.is_finite() => squared_error += (found - (point * point + point)).powi(2),
            Ok(_) | Err(_) => {
                return Evaluation {
                    raw_fitness: FAILURE_FITNESS,
                    gas_used: Gas::new(gas_used),
                    succeeded: false,
                }
            }
        }
    }
    Evaluation {
        raw_fitness: -squared_error.min(1.0e6),
        gas_used: Gas::new(gas_used),
        succeeded: true,
    }
}

fn tournament(population: &[AstBuffer], fitness: &[f64], random: &mut RandomSource) -> usize {
    let mut best: usize = random.below(population.len());
    for _ in 0..2 {
        let challenger: usize = random.below(population.len());
        if fitness[challenger] > fitness[best] {
            best = challenger;
        }
    }
    best
}

fn evolve(parsimony: Parsimony, seed: u64) -> Outcome {
    let vocabulary: Vocabulary = Vocabulary::new(parameters()).allow_operators(
        carbide_ast::BinaryOperator::ALL
            .into_iter()
            .take(4)
            .map(carbide_ast::Operator::from),
    );
    let mut random: RandomSource = RandomSource::new(seed);
    let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
    let mutator: Mutator<'_> = Mutator::new(&vocabulary, MutationConfig::default());
    let adaptive: AdaptiveGas = AdaptiveGas::default();
    let mut gas_limit: Gas = adaptive.initial_limit();
    let mut gas_limits: Vec<Gas> = vec![gas_limit];
    let mut population: Vec<AstBuffer> = generator
        .seed_population(TypeId::F64, POPULATION_SIZE, 4, &mut random)
        .unwrap();
    let mut failures: usize = 0;
    for _ in 0..GENERATIONS {
        let evaluations: Vec<Evaluation> = population
            .iter()
            .map(|candidate: &AstBuffer| evaluate(candidate, gas_limit))
            .collect();
        failures += evaluations
            .iter()
            .filter(|evaluation: &&Evaluation| !evaluation.succeeded)
            .count();
        let fitness: Vec<f64> = population
            .iter()
            .zip(&evaluations)
            .map(|(candidate, evaluation): (&AstBuffer, &Evaluation)| {
                parsimony.adjusted_fitness(evaluation.raw_fitness, candidate)
            })
            .collect();
        let used: Vec<Gas> = evaluations
            .iter()
            .filter(|evaluation: &&Evaluation| evaluation.succeeded)
            .map(|evaluation: &Evaluation| evaluation.gas_used)
            .collect();
        gas_limit = adaptive.next_limit(gas_limit, &used);
        gas_limits.push(gas_limit);
        let mut next: Vec<AstBuffer> = Vec::with_capacity(POPULATION_SIZE);
        while next.len() < POPULATION_SIZE {
            let first: &AstBuffer = &population[tournament(&population, &fitness, &mut random)];
            let child: AstBuffer = if random.chance(0.8) {
                let second: &AstBuffer = &population[tournament(&population, &fitness, &mut random)];
                Crossover::swap(first, second, &vocabulary, &mut random).unwrap().0
            } else {
                mutator.mutate(first, &mut random).unwrap()
            };
            next.push(child);
        }
        population = next;
    }
    let total: u32 = population.iter().map(AstBuffer::node_count).sum();
    Outcome {
        mean_size: total as f64 / POPULATION_SIZE as f64,
        gas_limits,
        failures,
    }
}

#[test]
fn test_parsimony_pressure_keeps_candidates_smaller_than_no_pressure() {
    let without: Outcome = evolve(Parsimony::new(0.0).unwrap(), 101);
    let with: Outcome = evolve(Parsimony::new(0.05).unwrap(), 101);
    assert!(
        with.mean_size < without.mean_size,
        "{} vs {}",
        with.mean_size,
        without.mean_size
    );
    // There is no hard depth limit, yet sizes stay modest.
    assert!(with.mean_size < 60.0);
}

#[test]
fn test_adaptive_gas_stays_within_its_bounds_during_evolution() {
    let outcome: Outcome = evolve(Parsimony::new(0.1).unwrap(), 202);
    // Failing candidates are penalized and the run goes on.
    assert!(outcome.failures > 0);
    assert_eq!(outcome.gas_limits.len(), GENERATIONS + 1);
    for limit in &outcome.gas_limits {
        assert!(Gas::new(500) <= *limit && *limit <= Gas::new(100_000), "{limit:?}");
    }
}

#[test]
fn test_a_candidate_that_needs_more_gas_than_its_limit_fails_with_gas_exhausted() {
    let vocabulary: Vocabulary = Vocabulary::new(parameters());
    let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
    let mut random: RandomSource = RandomSource::new(303);
    let candidate: AstBuffer = generator
        .generate(TypeId::F64, 6, crate::generator::GrowthMethod::Full, &mut random)
        .unwrap();
    let values: [LiteralValue; 1] = [LiteralValue::F64(1.0)];
    let (_, needed): (Result<Value, VmError>, Gas) =
        Candidates::run_measured(&candidate, &parameters(), &values, Gas::UNLIMITED);
    assert!(needed.steps() > 10);
    let (starved, used): (Result<Value, VmError>, Gas) =
        Candidates::run_measured(&candidate, &parameters(), &values, Gas::new(10));
    assert_eq!(starved, Err(VmError::GasExhausted));
    assert_eq!(used, Gas::new(10));
}

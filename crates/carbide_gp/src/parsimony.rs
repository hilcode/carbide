use crate::error::GpError;
use carbide_ast::AstBuffer;

/// Soft parsimony pressure: a candidate loses fitness in proportion to its size, which keeps trees from growing
/// without a hard limit on their depth.
///
/// `adjusted fitness = raw fitness - coefficient * node count`, where bigger fitness is better.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parsimony {
    coefficient: f64,
}

impl Parsimony {
    /// Fails unless the coefficient is a finite number that is zero or more.
    pub fn new(coefficient: f64) -> Result<Self, GpError> {
        if coefficient.is_finite() && coefficient >= 0.0 {
            Ok(Self { coefficient })
        } else {
            Err(GpError::InvalidParsimonyCoefficient(coefficient))
        }
    }

    #[must_use]
    pub fn coefficient(self) -> f64 {
        self.coefficient
    }

    /// The penalty for the candidate: its coefficient times the number of nodes in the tree.
    #[must_use]
    pub fn penalty(self, candidate: &AstBuffer) -> f64 {
        self.coefficient * f64::from(candidate.node_count())
    }

    #[must_use]
    pub fn adjusted_fitness(self, raw_fitness: f64, candidate: &AstBuffer) -> f64 {
        raw_fitness - self.penalty(candidate)
    }
}

#[cfg(test)]
mod tests {
    use super::Parsimony;
    use crate::error::GpError;
    use crate::test_support::Candidates;
    use carbide_ast::{AstBuffer, BinaryOperator, LiteralValue, NodeSpec, Operator};
    use carbide_types::TypeId;

    fn sum() -> AstBuffer {
        Candidates::tree(vec![
            NodeSpec::literal(LiteralValue::F64(1.0)),
            NodeSpec::literal(LiteralValue::F64(2.0)),
            NodeSpec::operator_call(Operator::Binary(BinaryOperator::Add), TypeId::F64),
        ])
    }

    #[test]
    fn test_the_penalty_is_proportional_to_the_node_count() {
        let single: AstBuffer = Candidates::single(NodeSpec::literal(LiteralValue::F64(1.0)));
        let parsimony: Parsimony = Parsimony::new(0.5).unwrap();
        assert_eq!(parsimony.penalty(&single), 0.5);
        assert_eq!(parsimony.penalty(&sum()), 1.5);
        assert_eq!(parsimony.adjusted_fitness(10.0, &sum()), 8.5);
        assert_eq!(parsimony.coefficient(), 0.5);
    }

    #[test]
    fn test_a_coefficient_of_zero_leaves_the_fitness_alone() {
        let parsimony: Parsimony = Parsimony::new(0.0).unwrap();
        assert_eq!(parsimony.adjusted_fitness(3.0, &sum()), 3.0);
    }

    #[test]
    fn test_the_coefficient_must_be_finite_and_not_negative() {
        for coefficient in [-0.1, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let error: GpError = Parsimony::new(coefficient).unwrap_err();
            assert!(matches!(error, GpError::InvalidParsimonyCoefficient(_)));
        }
    }
}

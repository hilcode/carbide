use crate::error::GpError;
use crate::random_source::RandomSource;
use crate::scope::{Binding, Scope};
use crate::tree::Tree;
use crate::vocabulary::Vocabulary;
use carbide_ast::{AstBuffer, NodeRef};

/// Subtree crossover: a subtree of one parent and a subtree of the other with the same `TypeId` change places.
///
/// Each subtree must be valid at the place of the other, so every variable that either of them uses without binding
/// itself has to be visible, with the same type, at both places. Swapping a subtree that uses `x` for one that uses
/// `x` and `y` therefore needs `y` in scope where the first one stands, even though the first one does not use it.
pub struct Crossover;

impl Crossover {
    /// Two offspring: the first parent with a subtree of the second, and the second parent with the subtree of the
    /// first that it replaces. The parents are not changed. Candidates of one function always have compatible roots,
    /// so this fails only for parents of different types.
    pub fn swap(
        first: &AstBuffer,
        second: &AstBuffer,
        vocabulary: &Vocabulary,
        random: &mut RandomSource,
    ) -> Result<(AstBuffer, AstBuffer), GpError> {
        let root_scope: Scope = vocabulary.root_scope();
        for (first_target, first_type_id) in random.shuffled(Tree::typed_nodes(first)) {
            let first_scope: Scope = Tree::scope_at(first, first_target, &root_scope)
                .expect("every node of a tree is reachable from its root");
            let first_needs: Vec<Binding> = Tree::free_variables(first_target);
            let candidates: Vec<NodeRef<'_>> = second.nodes_of_type(first_type_id);
            for second_target in random.shuffled(candidates) {
                let second_scope: Scope = Tree::scope_at(second, second_target, &root_scope)
                    .expect("every node of a tree is reachable from its root");
                let second_needs: Vec<Binding> = Tree::free_variables(second_target);
                if first_scope.provides(&second_needs) && second_scope.provides(&first_needs) {
                    return Self::exchange(first, first_target, second, second_target);
                }
            }
        }
        Err(GpError::NoCompatibleSubtrees)
    }

    fn exchange(
        first: &AstBuffer,
        first_target: NodeRef<'_>,
        second: &AstBuffer,
        second_target: NodeRef<'_>,
    ) -> Result<(AstBuffer, AstBuffer), GpError> {
        let first_subtree: AstBuffer = first.extract_subtree(first_target)?;
        let second_subtree: AstBuffer = second.extract_subtree(second_target)?;
        Ok((
            first.with_subtree_replaced(first_target, &second_subtree)?,
            second.with_subtree_replaced(second_target, &first_subtree)?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::Crossover;
    use crate::error::GpError;
    use crate::generator::{Generator, GrowthMethod};
    use crate::random_source::RandomSource;
    use crate::test_support::Candidates;
    use crate::vocabulary::Vocabulary;
    use carbide_ast::{
        AstBuffer, BinaryOperator, LiteralValue, NodeKind, NodeRef, NodeSpec, Operator, ParameterDefinition,
    };
    use carbide_types::TypeId;

    fn vocabulary() -> Vocabulary {
        Vocabulary::new(vec![
            ParameterDefinition::new("x", TypeId::F64),
            ParameterDefinition::new("count", TypeId::I32),
        ])
    }

    #[test]
    fn test_both_offspring_are_valid_and_together_as_big_as_the_parents() {
        let vocabulary: Vocabulary = vocabulary();
        let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
        let mut random: RandomSource = RandomSource::new(21);
        for type_id in [TypeId::F64, TypeId::I32, TypeId::BOOL] {
            for _ in 0..100 {
                let first: AstBuffer = generator.generate(type_id, 5, GrowthMethod::Grow, &mut random).unwrap();
                let second: AstBuffer = generator.generate(type_id, 5, GrowthMethod::Full, &mut random).unwrap();
                let (one, two): (AstBuffer, AstBuffer) =
                    Crossover::swap(&first, &second, &vocabulary, &mut random).unwrap();
                Candidates::assert_runs_as(&one, vocabulary.parameters(), type_id);
                Candidates::assert_runs_as(&two, vocabulary.parameters(), type_id);
                assert_eq!(
                    one.node_count() + two.node_count(),
                    first.node_count() + second.node_count()
                );
            }
        }
    }

    #[test]
    fn test_the_parents_are_not_changed_and_offspring_differ_from_them() {
        let vocabulary: Vocabulary = vocabulary();
        let generator: Generator = Generator::new(&vocabulary, &vocabulary.root_scope());
        let mut random: RandomSource = RandomSource::new(22);
        let first: AstBuffer = generator
            .generate(TypeId::F64, 5, GrowthMethod::Full, &mut random)
            .unwrap();
        let second: AstBuffer = generator
            .generate(TypeId::F64, 5, GrowthMethod::Full, &mut random)
            .unwrap();
        let (first_before, second_before): (AstBuffer, AstBuffer) = (first.clone(), second.clone());
        let mut seen_different: bool = false;
        for _ in 0..20 {
            let (one, _): (AstBuffer, AstBuffer) = Crossover::swap(&first, &second, &vocabulary, &mut random).unwrap();
            seen_different |= one != first;
        }
        assert_eq!(first, first_before);
        assert_eq!(second, second_before);
        assert!(seen_different);
    }

    #[test]
    fn test_swapping_single_nodes_exchanges_them() {
        let vocabulary: Vocabulary = vocabulary();
        let first: AstBuffer = Candidates::single(NodeSpec::literal(LiteralValue::F64(1.0)));
        let second: AstBuffer = Candidates::single(NodeSpec::variable("x", TypeId::F64));
        let mut random: RandomSource = RandomSource::new(23);
        let (one, two): (AstBuffer, AstBuffer) = Crossover::swap(&first, &second, &vocabulary, &mut random).unwrap();
        assert_eq!(one, second);
        assert_eq!(two, first);
    }

    #[test]
    fn test_parents_of_different_types_have_no_compatible_subtrees() {
        let vocabulary: Vocabulary = vocabulary();
        let first: AstBuffer = Candidates::single(NodeSpec::literal(LiteralValue::F64(1.0)));
        let second: AstBuffer = Candidates::single(NodeSpec::literal(LiteralValue::Bool(true)));
        let mut random: RandomSource = RandomSource::new(24);
        assert_eq!(
            Crossover::swap(&first, &second, &vocabulary, &mut random),
            Err(GpError::NoCompatibleSubtrees)
        );
    }

    /// `(let y 2.0 (+ y x))`, a candidate whose body uses a variable of its own.
    fn tree_with_a_local_variable() -> AstBuffer {
        Candidates::tree(vec![
            NodeSpec::literal(LiteralValue::F64(2.0)),
            NodeSpec::variable("y", TypeId::F64),
            NodeSpec::variable("x", TypeId::F64),
            NodeSpec::operator_call(Operator::Binary(BinaryOperator::Add), TypeId::F64),
            NodeSpec::local_let("y", TypeId::F64),
        ])
    }

    #[test]
    fn test_a_subtree_never_lands_where_its_variables_are_not_visible() {
        let vocabulary: Vocabulary = vocabulary();
        let with_local: AstBuffer = tree_with_a_local_variable();
        let plain: AstBuffer = Candidates::single(NodeSpec::literal(LiteralValue::F64(9.0)));
        let mut random: RandomSource = RandomSource::new(25);
        for _ in 0..200 {
            // `y` may go only to a place below a `let y`, and `plain` has no such place; a compile failure on an
            // unbound variable would show up here.
            for (first, second) in [(&plain, &with_local), (&with_local, &plain), (&with_local, &with_local)] {
                let (one, two): (AstBuffer, AstBuffer) =
                    Crossover::swap(first, second, &vocabulary, &mut random).unwrap();
                Candidates::assert_runs_as(&one, vocabulary.parameters(), TypeId::F64);
                Candidates::assert_runs_as(&two, vocabulary.parameters(), TypeId::F64);
            }
        }
    }

    #[test]
    fn test_a_subtree_that_binds_its_own_variables_can_move_anywhere() {
        let vocabulary: Vocabulary = vocabulary();
        let with_local: AstBuffer = tree_with_a_local_variable();
        let plain: AstBuffer = Candidates::single(NodeSpec::literal(LiteralValue::F64(9.0)));
        let mut random: RandomSource = RandomSource::new(26);
        let moved: bool = (0..200).any(|_: i32| {
            let (one, _): (AstBuffer, AstBuffer) =
                Crossover::swap(&plain, &with_local, &vocabulary, &mut random).unwrap();
            let found: bool = one
                .tree_preorder()
                .any(|node: NodeRef<'_>| matches!(node.kind(), NodeKind::LocalLet { .. }));
            found
        });
        assert!(moved);
    }
}

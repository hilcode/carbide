use crate::buffer::AstBuffer;
use crate::error::AstError;
use crate::kind::NodeKind;
use crate::node_limit::NodeLimit;
use crate::node_ref::NodeRef;
use crate::rewrite_arena::{ArenaNode, ArenaNodeId, RewriteArena};
use crate::rule::SimplificationRule;
use crate::rule_application::RuleApplication;
use crate::standard_rules::StandardRules;
use carbide_types::TypeId;
use smallvec::SmallVec;

/// Reduces expressions with the standard rules and the rules of a domain.
///
/// One pass rewrites every node once, children first, and reduces a node as long as a rule applies to it. The nodes
/// that a rule builds are reduced at once too, so the one pass leaves nothing reducible, and it takes time
/// proportional to the size of the tree times the number of rules. The standard rules and every `SimplificationRule`
/// make the tree strictly smaller, so a node can only be reduced as many times as the tree has nodes, and
/// simplification always ends.
#[derive(Debug, Clone)]
pub struct Simplifier {
    rules: Vec<SimplificationRule>,
    node_limit: NodeLimit,
}

impl Default for Simplifier {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Simplifier {
    /// A simplifier that applies the standard rules, then `rules` in the order given.
    #[must_use]
    pub fn new(rules: Vec<SimplificationRule>) -> Self {
        Self {
            rules,
            node_limit: NodeLimit::UNLIMITED,
        }
    }

    /// This simplifier, but failing with `AstError::TooManyNodes` once a pass has built more than `node_limit` nodes.
    /// Without a limit, a pass is bounded only by the number of nodes that `ArenaNodeId` can number. The nodes that a
    /// pass builds include the ones that a rewrite leaves behind, so the limit is on the work, not on the result.
    #[must_use]
    pub fn with_node_limit(mut self, node_limit: NodeLimit) -> Self {
        self.node_limit = node_limit;
        self
    }

    /// The simplified copy of `buffer`.
    pub fn simplify(&self, buffer: &AstBuffer) -> Result<AstBuffer, AstError> {
        let mut pass: RewritePass = RewritePass {
            simplifier: self,
            arena: RewriteArena::with_node_limit(self.node_limit),
        };
        let root: ArenaNodeId = pass.rewrite(buffer.root())?;
        pass.arena.into_buffer(root)
    }

    fn apply_rules(&self, arena: &mut RewriteArena, node_id: ArenaNodeId) -> Result<Option<ArenaNodeId>, AstError> {
        for rule in &self.rules {
            if let Some(replacement_id) = RuleApplication::apply(arena, rule, node_id)? {
                return Ok(Some(replacement_id));
            }
        }
        Ok(None)
    }
}

/// One bottom-up rewrite of a tree into a fresh arena.
struct RewritePass<'pass> {
    simplifier: &'pass Simplifier,
    arena: RewriteArena,
}

impl RewritePass<'_> {
    fn rewrite(&mut self, source: NodeRef<'_>) -> Result<ArenaNodeId, AstError> {
        let mut children: SmallVec<[ArenaNodeId; 2]> = SmallVec::new();
        for child in source.children() {
            children.push(self.rewrite(child)?);
        }
        let rebuilt_id: ArenaNodeId =
            self.arena
                .push(ArenaNode::new(source.type_id(), source.kind().clone(), children))?;
        self.reduce(rebuilt_id)
    }

    /// Reduces `node_id` until no rule applies to it. Its children are already reduced. A reduction either returns a
    /// node that exists, which is reduced already, or builds new nodes, and those are not reduced yet.
    fn reduce(&mut self, node_id: ArenaNodeId) -> Result<ArenaNodeId, AstError> {
        let first_new_id: ArenaNodeId = self.arena.next_id();
        let reduced_id: Option<ArenaNodeId> = match StandardRules::reduce(&mut self.arena, node_id)? {
            Some(reduced_id) => Some(reduced_id),
            None => self.simplifier.apply_rules(&mut self.arena, node_id)?,
        };
        match reduced_id {
            Some(reduced_id) => self.reduce_new_nodes(reduced_id, first_new_id),
            None => Ok(node_id),
        }
    }

    /// Reduces the nodes below `node_id` that are at `first_new_id` or later in the arena, children first.
    fn reduce_new_nodes(&mut self, node_id: ArenaNodeId, first_new_id: ArenaNodeId) -> Result<ArenaNodeId, AstError> {
        if node_id < first_new_id {
            return Ok(node_id);
        }
        let node: &ArenaNode = self.arena.node(node_id);
        let type_id: TypeId = node.type_id();
        let kind: NodeKind = node.kind().clone();
        let old_children: SmallVec<[ArenaNodeId; 2]> = SmallVec::from_slice(node.children());
        let mut children: SmallVec<[ArenaNodeId; 2]> = SmallVec::new();
        for &child_id in &old_children {
            children.push(self.reduce_new_nodes(child_id, first_new_id)?);
        }
        let rebuilt_id: ArenaNodeId = if children == old_children {
            node_id
        } else {
            self.arena.push(ArenaNode::new(type_id, kind, children))?
        };
        self.reduce(rebuilt_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::BinaryOperator::{Add, And, Divide, Equal, Multiply, NotEqual, Or, Remainder, Subtract, Xor};
    use crate::builtin::{Operator, UnaryOperator};
    use crate::test_support::Expression;
    use carbide_types::TypeId;

    fn simplified(simplifier: &Simplifier, expression: &Expression) -> AstBuffer {
        simplifier.simplify(&expression.build()).unwrap()
    }

    fn standard(expression: &Expression) -> AstBuffer {
        simplified(&Simplifier::default(), expression)
    }

    fn assert_simplifies_to(expression: Expression, expected: Expression) {
        assert_eq!(standard(&expression), expected.build());
    }

    #[test]
    fn test_single_node_is_unchanged() {
        assert_simplifies_to(Expression::i32(7), Expression::i32(7));
        assert_simplifies_to(Expression::i32_variable("x"), Expression::i32_variable("x"));
    }

    #[test]
    fn test_additive_identity() {
        let x: Expression = Expression::i32_variable("x");
        assert_simplifies_to(Expression::i32_binary(Add, Expression::i32(0), x.clone()), x.clone());
        assert_simplifies_to(Expression::i32_binary(Add, x.clone(), Expression::i32(0)), x.clone());
        assert_simplifies_to(Expression::i32_binary(Subtract, x.clone(), Expression::i32(0)), x);
    }

    #[test]
    fn test_multiplicative_identity_and_zero() {
        let x: Expression = Expression::i32_variable("x");
        assert_simplifies_to(
            Expression::i32_binary(Multiply, Expression::i32(1), x.clone()),
            x.clone(),
        );
        assert_simplifies_to(
            Expression::i32_binary(Multiply, x.clone(), Expression::i32(1)),
            x.clone(),
        );
        assert_simplifies_to(Expression::i32_binary(Divide, x.clone(), Expression::i32(1)), x.clone());
        assert_simplifies_to(
            Expression::i32_binary(Multiply, Expression::i32(0), x.clone()),
            Expression::i32(0),
        );
        assert_simplifies_to(
            Expression::i32_binary(Multiply, x, Expression::i32(0)),
            Expression::i32(0),
        );
    }

    #[test]
    fn test_boolean_identity_and_absorption() {
        let flag: Expression = Expression::Variable("flag", TypeId::BOOL);
        let boolean = |operator, left, right| Expression::binary(operator, TypeId::BOOL, left, right);
        assert_simplifies_to(boolean(And, flag.clone(), Expression::boolean(true)), flag.clone());
        assert_simplifies_to(boolean(And, Expression::boolean(true), flag.clone()), flag.clone());
        assert_simplifies_to(
            boolean(And, flag.clone(), Expression::boolean(false)),
            Expression::boolean(false),
        );
        assert_simplifies_to(
            boolean(Or, Expression::boolean(true), flag.clone()),
            Expression::boolean(true),
        );
        assert_simplifies_to(boolean(Or, flag.clone(), Expression::boolean(false)), flag);
    }

    #[test]
    fn test_identical_operands() {
        let x: Expression = Expression::i32_variable("x");
        let shared: Expression = Expression::i32_binary(Add, x.clone(), Expression::i32(5));
        assert_simplifies_to(
            Expression::i32_binary(Subtract, shared.clone(), shared.clone()),
            Expression::i32(0),
        );
        assert_simplifies_to(
            Expression::binary(Equal, TypeId::BOOL, shared.clone(), shared.clone()),
            Expression::boolean(true),
        );
        assert_simplifies_to(
            Expression::binary(NotEqual, TypeId::BOOL, shared.clone(), shared),
            Expression::boolean(false),
        );
        let other: Expression = Expression::i32_variable("y");
        let different: Expression = Expression::i32_binary(Subtract, x.clone(), other.clone());
        assert_simplifies_to(different.clone(), different);
    }

    #[test]
    fn test_branch_elimination() {
        let branch = |condition: bool| {
            Expression::Branch(
                TypeId::I32,
                Box::new([Expression::boolean(condition), Expression::i32(1), Expression::i32(2)]),
            )
        };
        assert_simplifies_to(branch(true), Expression::i32(1));
        assert_simplifies_to(branch(false), Expression::i32(2));
        let unknown: Expression = Expression::Branch(
            TypeId::I32,
            Box::new([
                Expression::Variable("flag", TypeId::BOOL),
                Expression::i32(1),
                Expression::i32(2),
            ]),
        );
        assert_simplifies_to(unknown.clone(), unknown);
    }

    #[test]
    fn test_constant_folding() {
        assert_simplifies_to(
            Expression::i32_binary(Add, Expression::i32(2), Expression::i32(3)),
            Expression::i32(5),
        );
        assert_simplifies_to(
            Expression::binary(Add, TypeId::F64, Expression::f64(2.0), Expression::f64(3.0)),
            Expression::f64(5.0),
        );
        assert_simplifies_to(Expression::not(Expression::boolean(true)), Expression::boolean(false));
    }

    #[test]
    fn test_failing_constants_are_left_for_run_time() {
        let division: Expression = Expression::i32_binary(Divide, Expression::i32(1), Expression::i32(0));
        assert_simplifies_to(division.clone(), division);
    }

    #[test]
    fn test_unfoldable_unary_operations_stay() {
        let square_root = |operand: Expression| {
            Expression::Operator(Operator::Unary(UnaryOperator::SquareRoot), TypeId::F64, vec![operand])
        };
        let negative: Expression = square_root(Expression::f64(-1.0));
        assert_simplifies_to(negative.clone(), negative);
        let unknown: Expression = square_root(Expression::Variable("x", TypeId::F64));
        assert_simplifies_to(unknown.clone(), unknown);
    }

    #[test]
    fn test_branch_on_a_condition_that_is_not_a_boolean_stays() {
        let branch: Expression = Expression::Branch(
            TypeId::I32,
            Box::new([Expression::i32(1), Expression::i32(2), Expression::i32(3)]),
        );
        assert_simplifies_to(branch.clone(), branch);
    }

    #[test]
    fn test_or_with_true_on_the_right() {
        let flag: Expression = Expression::Variable("flag", TypeId::BOOL);
        assert_simplifies_to(
            Expression::binary(Or, TypeId::BOOL, flag, Expression::boolean(true)),
            Expression::boolean(true),
        );
    }

    #[test]
    fn test_identical_operands_without_a_matching_result_stay() {
        let flag: Expression = Expression::Variable("flag", TypeId::BOOL);
        let no_zero: Expression = Expression::binary(Subtract, TypeId::BOOL, flag.clone(), flag.clone());
        assert_simplifies_to(no_zero.clone(), no_zero);
        let wrong_type: Expression = Expression::binary(Equal, TypeId::I32, flag.clone(), flag);
        assert_simplifies_to(wrong_type.clone(), wrong_type);
    }

    #[test]
    fn test_shared_subtrees_are_the_same_expression() {
        let halved_sum = |operand: Expression| {
            Expression::i32_binary(
                Divide,
                Expression::i32_binary(Add, operand.clone(), operand),
                Expression::i32(2),
            )
        };
        let metavariable: Expression = Expression::Variable("$a", TypeId::I32);
        let replacement: Expression = Expression::i32_binary(Subtract, metavariable.clone(), metavariable.clone());
        let rule: SimplificationRule =
            SimplificationRule::new(halved_sum(metavariable).build(), replacement.build()).unwrap();
        let simplifier: Simplifier = Simplifier::new(vec![rule]);
        let expression: Expression = halved_sum(Expression::i32_variable("x"));
        assert_eq!(simplified(&simplifier, &expression), Expression::i32(0).build());
    }

    #[test]
    fn test_and_with_false_on_the_left_and_or_with_false_on_the_left() {
        let flag: Expression = Expression::Variable("flag", TypeId::BOOL);
        let boolean = |operator, left, right| Expression::binary(operator, TypeId::BOOL, left, right);
        assert_simplifies_to(
            boolean(And, Expression::boolean(false), flag.clone()),
            Expression::boolean(false),
        );
        assert_simplifies_to(boolean(Or, Expression::boolean(false), flag.clone()), flag);
    }

    #[test]
    fn test_user_rule_does_not_match_a_node_of_another_type() {
        let pattern: Expression =
            Expression::i32_binary(Add, Expression::Variable("$e", TypeId::I32), Expression::i32(7));
        let rule: SimplificationRule = SimplificationRule::new(pattern.build(), Expression::i32(7).build()).unwrap();
        let simplifier: Simplifier = Simplifier::new(vec![rule]);
        let float_sum: Expression = Expression::binary(
            Add,
            TypeId::F64,
            Expression::Variable("a", TypeId::F64),
            Expression::f64(7.0),
        );
        assert_eq!(simplified(&simplifier, &float_sum), float_sum.build());
    }

    #[test]
    fn test_a_pass_that_builds_too_many_nodes_fails_at_any_step() {
        let a: Expression = Expression::Variable("$a", TypeId::I32);
        let b: Expression = Expression::Variable("$b", TypeId::I32);
        // `(/ (+ (+ (+ $a 1) 2) 3) $b)` becomes `(- (+ (* $a 1) 0) $b)`, which is reduced further to `(- $a $b)`.
        let nested_sum = |operand: Expression| {
            Expression::i32_binary(
                Add,
                Expression::i32_binary(
                    Add,
                    Expression::i32_binary(Add, operand, Expression::i32(1)),
                    Expression::i32(2),
                ),
                Expression::i32(3),
            )
        };
        let pattern: Expression = Expression::i32_binary(Divide, nested_sum(a.clone()), b.clone());
        let replacement: Expression = Expression::i32_binary(
            Subtract,
            Expression::i32_binary(
                Add,
                Expression::i32_binary(Multiply, a, Expression::i32(1)),
                Expression::i32(0),
            ),
            b,
        );
        let rule: SimplificationRule = SimplificationRule::new(pattern.build(), replacement.build()).unwrap();
        let simplifier: Simplifier = Simplifier::new(vec![rule]);
        let x: Expression = Expression::i32_variable("x");
        let y: Expression = Expression::i32_variable("y");
        let expressions: [Expression; 2] = [
            Expression::i32_binary(Divide, nested_sum(x.clone()), y),
            Expression::i32_binary(
                Add,
                Expression::i32_binary(Multiply, Expression::i32(2), Expression::i32(3)),
                x,
            ),
        ];
        let mut failures: usize = 0;
        for expression in &expressions {
            let source: AstBuffer = expression.build();
            let unlimited: AstBuffer = simplifier.simplify(&source).unwrap();
            let node_count: u32 = u32::try_from(source.node_refs().len()).unwrap();
            for node_limit in (0..=node_count * 3).map(NodeLimit::new) {
                match simplifier.clone().with_node_limit(node_limit).simplify(&source) {
                    Ok(simplified) => assert_eq!(simplified, unlimited),
                    Err(error) => {
                        assert_eq!(error, AstError::TooManyNodes);
                        failures += 1;
                    }
                }
            }
        }
        assert!(failures > 0);
    }

    #[test]
    fn test_double_negation() {
        let flag: Expression = Expression::Variable("flag", TypeId::BOOL);
        assert_simplifies_to(Expression::not(Expression::not(flag.clone())), flag);
    }

    #[test]
    fn test_deeply_nested_tree_collapses_in_one_call() {
        let mut expression: Expression = Expression::i32_variable("x");
        for _ in 0..100 {
            expression = Expression::i32_binary(Add, Expression::i32(0), expression);
            expression = Expression::i32_binary(Multiply, expression, Expression::i32(1));
        }
        assert_simplifies_to(expression, Expression::i32_variable("x"));
    }

    #[test]
    fn test_reductions_cascade_upwards() {
        let x: Expression = Expression::i32_variable("x");
        let zero: Expression = Expression::i32_binary(Subtract, x.clone(), x.clone());
        assert_simplifies_to(
            Expression::i32_binary(
                Add,
                zero,
                Expression::i32_binary(Multiply, Expression::i32(2), Expression::i32(0)),
            ),
            Expression::i32(0),
        );
    }

    #[test]
    fn test_simplified_buffer_has_no_leftover_nodes() {
        let x: Expression = Expression::i32_variable("x");
        let result: AstBuffer = standard(&Expression::i32_binary(Add, Expression::i32(0), x));
        assert_eq!(result.node_refs().len(), 1);
    }

    #[test]
    fn test_user_rule_with_repeated_metavariable() {
        let i32_type: TypeId = TypeId::I32;
        let distance = |left: Expression, right: Expression| Expression::i32_binary(Divide, left, right);
        let pattern: Expression = distance(
            Expression::Variable("$p", i32_type),
            Expression::Variable("$p", i32_type),
        );
        let rule: SimplificationRule = SimplificationRule::new(pattern.build(), Expression::i32(1).build()).unwrap();
        let simplifier: Simplifier = Simplifier::new(vec![rule]);
        let x: Expression = Expression::i32_variable("x");
        assert_eq!(
            simplified(&simplifier, &distance(x.clone(), x.clone())),
            Expression::i32(1).build()
        );
        let unrelated: Expression = distance(x.clone(), Expression::i32_variable("y"));
        assert_eq!(simplified(&simplifier, &unrelated), unrelated.build());
    }

    #[test]
    fn test_user_rule_matches_below_the_root_and_keeps_bound_subtrees() {
        let metavariable: Expression = Expression::Variable("$e", TypeId::I32);
        let pattern: Expression = Expression::i32_binary(
            Subtract,
            Expression::i32_binary(Add, metavariable.clone(), Expression::i32(1)),
            Expression::i32(1),
        );
        let simplifier: Simplifier =
            Simplifier::new(vec![
                SimplificationRule::new(pattern.build(), metavariable.build()).unwrap()
            ]);
        let x: Expression = Expression::i32_variable("x");
        let bound: Expression = Expression::i32_binary(Multiply, x.clone(), Expression::i32_variable("z"));
        let wrap = |inner: Expression| {
            Expression::i32_binary(
                Subtract,
                Expression::i32_binary(Add, inner, Expression::i32(1)),
                Expression::i32(1),
            )
        };
        let input: Expression = Expression::i32_binary(Add, Expression::i32_variable("y"), wrap(bound.clone()));
        let expected: Expression = Expression::i32_binary(Add, Expression::i32_variable("y"), bound);
        assert_eq!(simplified(&simplifier, &input), expected.build());
    }

    #[test]
    fn test_user_rule_does_not_match_a_metavariable_of_another_type() {
        let pattern: Expression = Expression::binary(
            Add,
            TypeId::F64,
            Expression::Variable("$e", TypeId::F64),
            Expression::f64(0.5),
        );
        let replacement: Expression = Expression::f64(0.5);
        let simplifier: Simplifier =
            Simplifier::new(vec![
                SimplificationRule::new(pattern.build(), replacement.build()).unwrap()
            ]);
        let matching: Expression = Expression::binary(
            Add,
            TypeId::F64,
            Expression::Variable("a", TypeId::F64),
            Expression::f64(0.5),
        );
        assert_eq!(simplified(&simplifier, &matching), replacement.build());
        let other_literal: Expression = Expression::binary(
            Add,
            TypeId::F64,
            Expression::Variable("a", TypeId::F64),
            Expression::f64(0.25),
        );
        assert_eq!(simplified(&simplifier, &other_literal), other_literal.build());
    }

    #[test]
    fn test_xor_with_false() {
        let flag: Expression = Expression::Variable("flag", TypeId::BOOL);
        let boolean = |left, right| Expression::binary(Xor, TypeId::BOOL, left, right);
        assert_simplifies_to(boolean(flag.clone(), Expression::boolean(false)), flag.clone());
        assert_simplifies_to(boolean(Expression::boolean(false), flag.clone()), flag);
    }

    #[test]
    fn test_identities_of_f32() {
        let x: Expression = Expression::Variable("x", TypeId::F32);
        let float = |operator, left, right| Expression::binary(operator, TypeId::F32, left, right);
        assert_simplifies_to(float(Add, x.clone(), Expression::f32(0.0)), x.clone());
        assert_simplifies_to(float(Multiply, Expression::f32(1.0), x.clone()), x.clone());
        assert_simplifies_to(float(Divide, x.clone(), Expression::f32(1.0)), x.clone());
        assert_simplifies_to(float(Multiply, x.clone(), Expression::f32(0.0)), Expression::f32(0.0));
        assert_simplifies_to(float(Subtract, x.clone(), x), Expression::f32(0.0));
    }

    #[test]
    fn test_float_division_and_remainder_fold() {
        let float = |operator, left: f64, right: f64| {
            Expression::binary(operator, TypeId::F64, Expression::f64(left), Expression::f64(right))
        };
        assert_simplifies_to(float(Divide, 7.0, 2.0), Expression::f64(3.5));
        assert_simplifies_to(float(Remainder, 5.5, 2.0), Expression::f64(1.5));
    }

    #[test]
    fn test_zero_and_negative_zero_are_the_same_expression() {
        let x: Expression = Expression::Variable("x", TypeId::F64);
        let divided_by = |divisor: f64| Expression::binary(Divide, TypeId::F64, x.clone(), Expression::f64(divisor));
        assert_simplifies_to(
            Expression::binary(Subtract, TypeId::F64, divided_by(0.0), divided_by(-0.0)),
            Expression::f64(0.0),
        );
    }

    #[test]
    fn test_unreduced_unknowns_stay_in_place() {
        let x: Expression = Expression::i32_variable("x");
        let y: Expression = Expression::i32_variable("y");
        let expression: Expression = Expression::i32_binary(Add, x, y);
        assert_simplifies_to(expression.clone(), expression);
    }

    /// `(- (- $a 1) 1)`
    fn subtracting_one_twice(operand: Expression) -> Expression {
        let subtract_one = |operand: Expression| Expression::i32_binary(Subtract, operand, Expression::i32(1));
        subtract_one(subtract_one(operand))
    }

    #[test]
    fn test_rule_replacement_is_reduced_at_its_root() {
        let metavariable: Expression = Expression::Variable("$a", TypeId::I32);
        let replacement: Expression = Expression::i32_binary(Add, metavariable.clone(), Expression::i32(0));
        let rule: SimplificationRule =
            SimplificationRule::new(subtracting_one_twice(metavariable).build(), replacement.build()).unwrap();
        let x: Expression = Expression::i32_variable("x");
        assert_eq!(
            simplified(&Simplifier::new(vec![rule]), &subtracting_one_twice(x.clone())),
            x.build()
        );
    }

    #[test]
    fn test_rule_replacement_is_reduced_below_its_root() {
        let metavariable: Expression = Expression::Variable("$a", TypeId::I32);
        let triple =
            |operand: Expression| subtracting_one_twice(Expression::i32_binary(Subtract, operand, Expression::i32(1)));
        let replacement: Expression = Expression::i32_binary(
            Add,
            Expression::i32_binary(Multiply, metavariable.clone(), Expression::i32(1)),
            Expression::i32(0),
        );
        let rule: SimplificationRule =
            SimplificationRule::new(triple(metavariable).build(), replacement.build()).unwrap();
        let x: Expression = Expression::i32_variable("x");
        assert_eq!(simplified(&Simplifier::new(vec![rule]), &triple(x.clone())), x.build());
    }

    #[test]
    fn test_standard_reduction_exposes_a_user_rule() {
        let metavariable: Expression = Expression::Variable("$e", TypeId::I32);
        let plus_one_minus_one = |operand: Expression| {
            Expression::i32_binary(
                Subtract,
                Expression::i32_binary(Add, operand, Expression::i32(1)),
                Expression::i32(1),
            )
        };
        let rule: SimplificationRule =
            SimplificationRule::new(plus_one_minus_one(metavariable.clone()).build(), metavariable.build()).unwrap();
        let x: Expression = Expression::i32_variable("x");
        let times_one: Expression = Expression::i32_binary(Multiply, Expression::i32(1), x.clone());
        assert_eq!(
            simplified(&Simplifier::new(vec![rule]), &plus_one_minus_one(times_one)),
            x.build()
        );
    }

    #[test]
    fn test_the_first_matching_rule_wins() {
        let metavariable: Expression = Expression::Variable("$a", TypeId::I32);
        let pattern: Expression = Expression::i32_binary(Multiply, metavariable.clone(), Expression::i32(2));
        let keep_operand: SimplificationRule = SimplificationRule::new(pattern.build(), metavariable.build()).unwrap();
        let become_two: SimplificationRule =
            SimplificationRule::new(pattern.build(), Expression::i32(2).build()).unwrap();
        let x: Expression = Expression::i32_variable("x");
        let input: Expression = Expression::i32_binary(Multiply, x.clone(), Expression::i32(2));
        let operand_first: Simplifier = Simplifier::new(vec![keep_operand.clone(), become_two.clone()]);
        assert_eq!(simplified(&operand_first, &input), x.build());
        let two_first: Simplifier = Simplifier::new(vec![become_two, keep_operand]);
        assert_eq!(simplified(&two_first, &input), Expression::i32(2).build());
    }
}

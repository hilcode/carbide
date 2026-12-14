use crate::builtin::{BinaryOperator, Operator, UnaryOperator};
use crate::callee::Callee;
use crate::constant_folding::ConstantFolding;
use crate::error::AstError;
use crate::kind::NodeKind;
use crate::literal::LiteralValue;
use crate::rewrite_arena::{ArenaNode, ArenaNodeId, RewriteArena};
use carbide_types::TypeId;
use smallvec::SmallVec;

/// The algebraic reductions that every domain gets: constant folding, identities, absorption, operands that cancel,
/// and branches with a known condition.
///
/// They keep the logical meaning of an expression, not its exact behaviour. `(* 0 $e)` becomes `0` even when `$e`
/// could have failed, and floats count as the numbers they stand for: `(- $e $e)` is `0` and `(== $e $e)` is `true`
/// even when `$e` is an infinity or `NaN`, and `-0.0` is the same number as `0.0`. Only constant folding is exact.
pub(crate) struct StandardRules;

impl StandardRules {
    /// The node that stands for the same value as `node_id` but is smaller, if a reduction applies.
    pub(crate) fn reduce(arena: &mut RewriteArena, node_id: ArenaNodeId) -> Result<Option<ArenaNodeId>, AstError> {
        let node: &ArenaNode = arena.node(node_id);
        let type_id: TypeId = node.type_id();
        let children: SmallVec<[ArenaNodeId; 2]> = SmallVec::from_slice(node.children());
        match (node.kind(), children.as_slice()) {
            (NodeKind::IfBranch, [condition, consequent, alternative]) => {
                Ok(Self::reduce_branch(arena, *condition, *consequent, *alternative))
            }
            (
                NodeKind::Call {
                    callee: Callee::Operator(Operator::Unary(operator)),
                },
                [operand],
            ) => {
                let operator: UnaryOperator = *operator;
                Self::reduce_unary(arena, type_id, operator, *operand)
            }
            (
                NodeKind::Call {
                    callee: Callee::Operator(Operator::Binary(operator)),
                },
                [left, right],
            ) => {
                let operator: BinaryOperator = *operator;
                Self::reduce_binary(arena, type_id, operator, *left, *right)
            }
            _ => Ok(None),
        }
    }

    fn reduce_branch(
        arena: &RewriteArena,
        condition: ArenaNodeId,
        consequent: ArenaNodeId,
        alternative: ArenaNodeId,
    ) -> Option<ArenaNodeId> {
        match arena.literal(condition)?.as_bool()? {
            true => Some(consequent),
            false => Some(alternative),
        }
    }

    fn reduce_unary(
        arena: &mut RewriteArena,
        type_id: TypeId,
        operator: UnaryOperator,
        operand: ArenaNodeId,
    ) -> Result<Option<ArenaNodeId>, AstError> {
        if let Some(literal_value) = arena.literal(operand) {
            let Some(folded) = ConstantFolding::unary(operator, literal_value) else {
                return Ok(None);
            };
            return Self::push_literal(arena, type_id, folded);
        }
        Ok(Self::reduce_double_negation(arena, operator, operand))
    }

    /// `(not (not $e))` is `$e`.
    fn reduce_double_negation(
        arena: &RewriteArena,
        operator: UnaryOperator,
        operand: ArenaNodeId,
    ) -> Option<ArenaNodeId> {
        if operator != UnaryOperator::Not {
            return None;
        }
        let inner: &ArenaNode = arena.node(operand);
        match (inner.kind(), inner.children()) {
            (
                NodeKind::Call {
                    callee: Callee::Operator(Operator::Unary(UnaryOperator::Not)),
                },
                [inner_operand],
            ) => Some(*inner_operand),
            _ => None,
        }
    }

    fn reduce_binary(
        arena: &mut RewriteArena,
        type_id: TypeId,
        operator: BinaryOperator,
        left: ArenaNodeId,
        right: ArenaNodeId,
    ) -> Result<Option<ArenaNodeId>, AstError> {
        if let (Some(left_literal), Some(right_literal)) = (arena.literal(left), arena.literal(right)) {
            let Some(folded) = ConstantFolding::binary(operator, left_literal, right_literal) else {
                return Ok(None);
            };
            return Self::push_literal(arena, type_id, folded);
        }
        if let Some(reduced) = Self::reduce_identity_or_absorption(arena, operator, left, right) {
            return Ok(Some(reduced));
        }
        if arena.subtrees_equal(left, right) {
            return Self::reduce_identical_operands(arena, type_id, operator);
        }
        Ok(None)
    }

    fn reduce_identity_or_absorption(
        arena: &RewriteArena,
        operator: BinaryOperator,
        left: ArenaNodeId,
        right: ArenaNodeId,
    ) -> Option<ArenaNodeId> {
        let left_literal: Option<&LiteralValue> = arena.literal(left);
        let right_literal: Option<&LiteralValue> = arena.literal(right);
        let is_zero = |literal: Option<&LiteralValue>| literal.is_some_and(LiteralValue::is_zero);
        let is_one = |literal: Option<&LiteralValue>| literal.is_some_and(LiteralValue::is_one);
        let is_bool =
            |literal: Option<&LiteralValue>, truth: bool| literal.and_then(LiteralValue::as_bool) == Some(truth);
        match operator {
            BinaryOperator::Add if is_zero(left_literal) => Some(right),
            BinaryOperator::Add | BinaryOperator::Subtract if is_zero(right_literal) => Some(left),
            BinaryOperator::Multiply if is_zero(left_literal) => Some(left),
            BinaryOperator::Multiply if is_zero(right_literal) => Some(right),
            BinaryOperator::Multiply if is_one(left_literal) => Some(right),
            BinaryOperator::Multiply | BinaryOperator::Divide if is_one(right_literal) => Some(left),
            BinaryOperator::And if is_bool(left_literal, true) => Some(right),
            BinaryOperator::And if is_bool(right_literal, true) => Some(left),
            BinaryOperator::And if is_bool(left_literal, false) => Some(left),
            BinaryOperator::And if is_bool(right_literal, false) => Some(right),
            BinaryOperator::Or if is_bool(left_literal, false) => Some(right),
            BinaryOperator::Or if is_bool(right_literal, false) => Some(left),
            BinaryOperator::Or if is_bool(left_literal, true) => Some(left),
            BinaryOperator::Or if is_bool(right_literal, true) => Some(right),
            BinaryOperator::Xor if is_bool(left_literal, false) => Some(right),
            BinaryOperator::Xor if is_bool(right_literal, false) => Some(left),
            _ => None,
        }
    }

    /// `(- $e $e)` is `0`, `(== $e $e)` is `true`, and `(!= $e $e)` is `false`.
    fn reduce_identical_operands(
        arena: &mut RewriteArena,
        type_id: TypeId,
        operator: BinaryOperator,
    ) -> Result<Option<ArenaNodeId>, AstError> {
        let literal_value: LiteralValue = match operator {
            BinaryOperator::Subtract => match LiteralValue::zero(type_id) {
                Some(zero) => zero,
                None => return Ok(None),
            },
            BinaryOperator::Equal => LiteralValue::Bool(true),
            BinaryOperator::NotEqual => LiteralValue::Bool(false),
            _ => return Ok(None),
        };
        Self::push_literal(arena, type_id, literal_value)
    }

    /// Adds `literal_value` as a node, unless its type is not the one that the reduced node had.
    fn push_literal(
        arena: &mut RewriteArena,
        type_id: TypeId,
        literal_value: LiteralValue,
    ) -> Result<Option<ArenaNodeId>, AstError> {
        if literal_value.type_id() != type_id {
            return Ok(None);
        }
        arena.push(ArenaNode::literal(literal_value)).map(Some)
    }
}

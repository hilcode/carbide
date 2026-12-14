use crate::buffer::AstBuffer;
use crate::kind::NodeKind;
use crate::name::VariableName;
use crate::node_ref::NodeRef;
use carbide_types::TypeId;
use std::collections::HashMap;
use thiserror::Error;

/// Why a pattern and a replacement do not make a simplification rule.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RuleError {
    #[error(
        "the replacement has {replacement_size} nodes and the pattern {pattern_size}; a rule must make an expression \
         smaller, or rewriting might never end"
    )]
    ReplacementNotSmaller {
        pattern_size: usize,
        replacement_size: usize,
    },
    #[error(
        "`{variable_name}` occurs {replacement_occurrences} times in the replacement but {pattern_occurrences} times in \
         the pattern; copying a matched expression could make the result bigger"
    )]
    MetavariableCopied {
        variable_name: VariableName,
        pattern_occurrences: usize,
        replacement_occurrences: usize,
    },
    #[error("the replacement uses `{0}`, which the pattern does not bind")]
    UnboundMetavariable(VariableName),
    #[error("`{variable_name}` is used with type {first_type:?} and with type {conflicting_type:?}")]
    MetavariableTypeConflict {
        variable_name: VariableName,
        first_type: TypeId,
        conflicting_type: TypeId,
    },
    #[error(
        "`{variable_name}` has type {pattern_type:?} in the pattern but type {replacement_type:?} in the replacement"
    )]
    MetavariableTypeChanged {
        variable_name: VariableName,
        pattern_type: TypeId,
        replacement_type: TypeId,
    },
    #[error("the pattern has type {pattern:?} but the replacement has type {replacement:?}")]
    TypeMismatch { pattern: TypeId, replacement: TypeId },
    #[error("the pattern is a lone metavariable, which matches every expression of its type")]
    BareMetavariable,
    #[error("`let` and `match` bind variable names, so they cannot be part of a rule")]
    BindingForm,
}

/// How often each metavariable occurs in a pattern or replacement, and with which type.
type MetavariableCounts = HashMap<VariableName, (TypeId, usize)>;

/// A domain-specific rewrite: wherever a subtree matches `pattern`, it may be replaced by `replacement`.
///
/// Every `Variable` node of a rule is a metavariable. In the pattern it matches any subtree of its type; when the
/// same name occurs more than once, the subtrees must be equal. The replacement may use the metavariables that the
/// pattern binds.
///
/// `new` only makes rules that always make an expression smaller: the replacement has fewer nodes than the pattern,
/// and no metavariable is copied more often than the pattern holds it, so each matched subtree that moves into the
/// result moves into at most as many places as it came from. That keeps simplification from running away. Rules that
/// keep the size, such as commuting operands, are not allowed for now.
#[derive(Debug, Clone, PartialEq)]
pub struct SimplificationRule {
    pattern: AstBuffer,
    replacement: AstBuffer,
}

impl SimplificationRule {
    /// The rule that rewrites `pattern` to `replacement`, if that is sound.
    pub fn new(pattern: AstBuffer, replacement: AstBuffer) -> Result<Self, RuleError> {
        if Self::has_binding_form(&pattern) || Self::has_binding_form(&replacement) {
            return Err(RuleError::BindingForm);
        }
        if matches!(pattern.root().kind(), NodeKind::Variable(_)) {
            return Err(RuleError::BareMetavariable);
        }
        let (pattern_type, replacement_type): (TypeId, TypeId) =
            (pattern.root().type_id(), replacement.root().type_id());
        if pattern_type != replacement_type {
            return Err(RuleError::TypeMismatch {
                pattern: pattern_type,
                replacement: replacement_type,
            });
        }
        let pattern_counts: MetavariableCounts = Self::count_metavariables(&pattern)?;
        let replacement_counts: MetavariableCounts = Self::count_metavariables(&replacement)?;
        Self::validate_metavariables(&pattern_counts, &replacement_counts)?;
        Self::validate_sizes(&pattern, &replacement)?;
        Ok(Self { pattern, replacement })
    }

    #[must_use]
    pub fn pattern(&self) -> &AstBuffer {
        &self.pattern
    }

    #[must_use]
    pub fn replacement(&self) -> &AstBuffer {
        &self.replacement
    }

    fn has_binding_form(buffer: &AstBuffer) -> bool {
        buffer
            .tree_preorder()
            .any(|node: NodeRef<'_>| matches!(node.kind(), NodeKind::LocalLet { .. } | NodeKind::Match { .. }))
    }

    fn count_metavariables(buffer: &AstBuffer) -> Result<MetavariableCounts, RuleError> {
        let mut counts: MetavariableCounts = MetavariableCounts::new();
        for node in buffer.tree_preorder() {
            let NodeKind::Variable(variable_name) = node.kind() else {
                continue;
            };
            let (type_id, occurrences): &mut (TypeId, usize) =
                counts.entry(variable_name.clone()).or_insert((node.type_id(), 0));
            if *type_id != node.type_id() {
                return Err(RuleError::MetavariableTypeConflict {
                    variable_name: variable_name.clone(),
                    first_type: *type_id,
                    conflicting_type: node.type_id(),
                });
            }
            *occurrences += 1;
        }
        Ok(counts)
    }

    /// Every metavariable of the replacement is bound by the pattern with the same type, and is not copied.
    fn validate_metavariables(pattern: &MetavariableCounts, replacement: &MetavariableCounts) -> Result<(), RuleError> {
        let mut replacement_entries: Vec<(&VariableName, &(TypeId, usize))> = replacement.iter().collect();
        replacement_entries
            .sort_by_key(|(variable_name, _): &(&VariableName, &(TypeId, usize))| variable_name.as_str());
        for (variable_name, (replacement_type, replacement_occurrences)) in replacement_entries {
            let Some((pattern_type, pattern_occurrences)) = pattern.get(variable_name) else {
                return Err(RuleError::UnboundMetavariable(variable_name.clone()));
            };
            if pattern_type != replacement_type {
                return Err(RuleError::MetavariableTypeChanged {
                    variable_name: variable_name.clone(),
                    pattern_type: *pattern_type,
                    replacement_type: *replacement_type,
                });
            }
            if replacement_occurrences > pattern_occurrences {
                return Err(RuleError::MetavariableCopied {
                    variable_name: variable_name.clone(),
                    pattern_occurrences: *pattern_occurrences,
                    replacement_occurrences: *replacement_occurrences,
                });
            }
        }
        Ok(())
    }

    /// `size(replacement) < size(pattern)`.
    fn validate_sizes(pattern: &AstBuffer, replacement: &AstBuffer) -> Result<(), RuleError> {
        let (pattern_size, replacement_size): (usize, usize) =
            (pattern.node_refs().len(), replacement.node_refs().len());
        if replacement_size >= pattern_size {
            return Err(RuleError::ReplacementNotSmaller {
                pattern_size,
                replacement_size,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::AstBuilder;
    use crate::builtin::BinaryOperator::{Add, Multiply, Subtract};
    use crate::literal::LiteralValue;
    use crate::node::NodeSpec;
    use crate::test_support::Expression;

    fn metavariable(name: &'static str) -> Expression {
        Expression::Variable(name, TypeId::I32)
    }

    /// `(+ $name 0)`
    fn plus_zero(operand: Expression) -> Expression {
        Expression::i32_binary(Add, operand, Expression::i32(0))
    }

    fn error_of(pattern: &Expression, replacement: &Expression) -> RuleError {
        SimplificationRule::new(pattern.build(), replacement.build()).unwrap_err()
    }

    #[test]
    fn test_shrinking_rule_is_accepted() {
        let pattern: Expression = Expression::i32_binary(Subtract, metavariable("$p"), metavariable("$p"));
        let rule: SimplificationRule = SimplificationRule::new(pattern.build(), Expression::i32(0).build()).unwrap();
        assert_eq!(rule.pattern(), &pattern.build());
        assert_eq!(rule.replacement(), &Expression::i32(0).build());
    }

    #[test]
    fn test_using_a_metavariable_less_often_than_the_pattern_is_accepted() {
        let pattern: Expression =
            Expression::i32_binary(Multiply, plus_zero(metavariable("$a")), plus_zero(metavariable("$a")));
        assert!(SimplificationRule::new(pattern.build(), plus_zero(metavariable("$a")).build()).is_ok());
    }

    #[test]
    fn test_rule_that_returns_a_bound_subtree_is_accepted() {
        let pattern: Expression = plus_zero(metavariable("$e"));
        assert!(SimplificationRule::new(pattern.build(), metavariable("$e").build()).is_ok());
    }

    #[test]
    fn test_equal_size_rule_is_rejected() {
        let pattern: Expression = Expression::i32_binary(Add, metavariable("$a"), metavariable("$b"));
        let swapped: Expression = Expression::i32_binary(Add, metavariable("$b"), metavariable("$a"));
        assert_eq!(
            error_of(&pattern, &swapped),
            RuleError::ReplacementNotSmaller {
                pattern_size: 3,
                replacement_size: 3
            }
        );
    }

    #[test]
    fn test_expanding_rule_is_rejected_with_both_sizes() {
        let pattern: Expression = plus_zero(metavariable("$e"));
        let bigger: Expression = plus_zero(pattern.clone());
        let error: RuleError = error_of(&pattern, &bigger);
        assert_eq!(
            error,
            RuleError::ReplacementNotSmaller {
                pattern_size: 3,
                replacement_size: 5
            }
        );
        assert!(error
            .to_string()
            .starts_with("the replacement has 5 nodes and the pattern 3"));
    }

    #[test]
    fn test_copying_a_metavariable_is_rejected() {
        let pattern: Expression =
            Expression::i32_binary(Multiply, plus_zero(metavariable("$a")), plus_zero(metavariable("$b")));
        let copying: Expression = Expression::i32_binary(Add, metavariable("$a"), metavariable("$a"));
        assert_eq!(
            error_of(&pattern, &copying),
            RuleError::MetavariableCopied {
                variable_name: "$a".into(),
                pattern_occurrences: 1,
                replacement_occurrences: 2
            }
        );
    }

    #[test]
    fn test_unbound_metavariable_is_rejected() {
        assert_eq!(
            error_of(&plus_zero(metavariable("$a")), &metavariable("$b")),
            RuleError::UnboundMetavariable("$b".into())
        );
    }

    #[test]
    fn test_metavariable_type_conflict_in_the_pattern_is_rejected() {
        let mixed: Expression =
            Expression::i32_binary(Add, metavariable("$a"), Expression::Variable("$a", TypeId::F64));
        assert_eq!(
            error_of(&mixed, &Expression::i32(0)),
            RuleError::MetavariableTypeConflict {
                variable_name: "$a".into(),
                first_type: TypeId::I32,
                conflicting_type: TypeId::F64
            }
        );
    }

    #[test]
    fn test_metavariable_type_conflict_between_pattern_and_replacement_is_rejected() {
        let pattern: Expression = plus_zero(plus_zero(metavariable("$a")));
        let replacement: Expression = plus_zero(Expression::Variable("$a", TypeId::F64));
        assert_eq!(
            error_of(&pattern, &replacement),
            RuleError::MetavariableTypeChanged {
                variable_name: "$a".into(),
                pattern_type: TypeId::I32,
                replacement_type: TypeId::F64
            }
        );
    }

    #[test]
    fn test_replacement_of_another_type_is_rejected() {
        assert_eq!(
            error_of(&plus_zero(metavariable("$a")), &Expression::f64(0.0)),
            RuleError::TypeMismatch {
                pattern: TypeId::I32,
                replacement: TypeId::F64
            }
        );
    }

    #[test]
    fn test_bare_metavariable_pattern_is_rejected() {
        assert_eq!(
            error_of(&metavariable("$a"), &Expression::i32(0)),
            RuleError::BareMetavariable
        );
    }

    #[test]
    fn test_binding_forms_are_rejected() {
        let mut builder: AstBuilder = AstBuilder::new();
        builder
            .push(NodeSpec::literal(LiteralValue::I32(1)))
            .push(NodeSpec::variable("$a", TypeId::I32))
            .push(NodeSpec::local_let("x", TypeId::I32));
        let binding: AstBuffer = builder.finish().unwrap();
        let error: RuleError = SimplificationRule::new(binding.clone(), Expression::i32(0).build()).unwrap_err();
        assert_eq!(error, RuleError::BindingForm);
        let error: RuleError = SimplificationRule::new(plus_zero(metavariable("$a")).build(), binding).unwrap_err();
        assert_eq!(error, RuleError::BindingForm);
    }
}

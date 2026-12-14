use crate::buffer::AstBuffer;
use crate::error::AstError;
use crate::kind::NodeKind;
use crate::name::VariableName;
use crate::node_ref::NodeRef;
use crate::rewrite_arena::{ArenaNode, ArenaNodeId, RewriteArena};
use crate::rule::SimplificationRule;
use smallvec::SmallVec;
use std::collections::HashMap;

/// The subtrees that a pattern's metavariables stand for.
type Bindings = HashMap<VariableName, ArenaNodeId>;

/// Matching a rule against a subtree and building its replacement.
pub(crate) struct RuleApplication;

impl RuleApplication {
    /// The replacement of `rule` for the subtree below `node_id`, built in `arena`, if the pattern matches there.
    pub(crate) fn apply(
        arena: &mut RewriteArena,
        rule: &SimplificationRule,
        node_id: ArenaNodeId,
    ) -> Result<Option<ArenaNodeId>, AstError> {
        let pattern: &AstBuffer = rule.pattern();
        let mut bindings: Bindings = Bindings::new();
        if !Self::matches(arena, pattern.root(), node_id, &mut bindings) {
            return Ok(None);
        }
        let replacement: &AstBuffer = rule.replacement();
        Self::instantiate(arena, replacement.root(), &bindings).map(Some)
    }

    fn matches(
        arena: &RewriteArena,
        pattern_node: NodeRef<'_>,
        subject_id: ArenaNodeId,
        bindings: &mut Bindings,
    ) -> bool {
        let subject: &ArenaNode = arena.node(subject_id);
        if pattern_node.type_id() != subject.type_id() {
            return false;
        }
        if let NodeKind::Variable(metavariable) = pattern_node.kind() {
            return match bindings.get(metavariable) {
                Some(&bound_id) => arena.subtrees_equal(bound_id, subject_id),
                None => {
                    bindings.insert(metavariable.clone(), subject_id);
                    true
                }
            };
        }
        pattern_node.kind() == subject.kind()
            && pattern_node.children().count() == subject.children().len()
            && pattern_node.children().zip(subject.children()).all(
                |(pattern_child, &subject_child): (NodeRef<'_>, &ArenaNodeId)| {
                    Self::matches(arena, pattern_child, subject_child, bindings)
                },
            )
    }

    /// Builds the replacement, putting the bound subtrees where the metavariables are. A validated rule binds every
    /// metavariable of its replacement in its pattern.
    fn instantiate(
        arena: &mut RewriteArena,
        replacement_node: NodeRef<'_>,
        bindings: &Bindings,
    ) -> Result<ArenaNodeId, AstError> {
        if let NodeKind::Variable(metavariable) = replacement_node.kind() {
            return Ok(*bindings
                .get(metavariable)
                .expect("a validated rule binds the metavariables of its replacement"));
        }
        let mut children: SmallVec<[ArenaNodeId; 2]> = SmallVec::new();
        for child in replacement_node.children() {
            children.push(Self::instantiate(arena, child, bindings)?);
        }
        arena.push(ArenaNode::new(
            replacement_node.type_id(),
            replacement_node.kind().clone(),
            children,
        ))
    }
}

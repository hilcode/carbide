use crate::scope::{Binding, Scope};
use carbide_ast::{AstBuffer, MatchPattern, NodeKind, NodeRef};
use carbide_types::TypeId;

/// Questions about the places in a tree where subtrees are cut out or put in.
pub(crate) struct Tree;

impl Tree {
    /// Every node of the buffer with its type.
    pub(crate) fn typed_nodes(buffer: &AstBuffer) -> Vec<(NodeRef<'_>, TypeId)> {
        buffer
            .node_refs()
            .map(|node: NodeRef<'_>| (node, node.type_id()))
            .collect()
    }

    /// The variables that are visible at `target`, given those visible at the root.
    pub(crate) fn scope_at(buffer: &AstBuffer, target: NodeRef<'_>, root_scope: &Scope) -> Option<Scope> {
        let mut scope: Scope = root_scope.clone();
        Self::descend(buffer.root(), target, &mut scope).then_some(scope)
    }

    /// The variables that the subtree uses without binding them itself.
    pub(crate) fn free_variables(subtree_root: NodeRef<'_>) -> Vec<Binding> {
        let mut free: Vec<Binding> = Vec::new();
        Self::collect_free(subtree_root, &mut Scope::default(), &mut free);
        free
    }

    /// The variables that the parent makes visible in its child number `child_index`.
    fn bindings_for_child(parent: NodeRef<'_>, children: &[NodeRef<'_>], child_index: usize) -> Vec<Binding> {
        match parent.kind() {
            NodeKind::LocalLet { variable_name } if child_index == 1 => {
                vec![Binding::new(variable_name.clone(), children[0].type_id())]
            }
            // The first child is the scrutinee; the bodies of the arms follow it.
            NodeKind::Match { patterns } if child_index >= 1 => {
                let mut bindings: Vec<Binding> = Vec::new();
                Self::collect_pattern_bindings(&patterns[child_index - 1], &mut bindings);
                bindings
            }
            _ => Vec::new(),
        }
    }

    fn collect_pattern_bindings(pattern: &MatchPattern, bindings: &mut Vec<Binding>) {
        match pattern {
            MatchPattern::Binding { variable_name, type_id } => {
                bindings.push(Binding::new(variable_name.clone(), *type_id));
            }
            MatchPattern::Constructor { fields, .. } => {
                for field in fields {
                    Self::collect_pattern_bindings(field, bindings);
                }
            }
        }
    }

    /// Walks to `target`, leaving `scope` as it is there. Returns whether `target` was found below `node`.
    fn descend(node: NodeRef<'_>, target: NodeRef<'_>, scope: &mut Scope) -> bool {
        if node == target {
            return true;
        }
        let children: Vec<NodeRef<'_>> = node.children().collect();
        for (child_index, child) in children.iter().enumerate() {
            let depth: usize = scope.len();
            scope.extend(Self::bindings_for_child(node, &children, child_index));
            if Self::descend(*child, target, scope) {
                return true;
            }
            scope.truncate(depth);
        }
        false
    }

    fn collect_free(node: NodeRef<'_>, bound: &mut Scope, free: &mut Vec<Binding>) {
        if let NodeKind::Variable(name) = node.kind() {
            if bound.resolve(name).is_none() {
                free.push(Binding::new(name.clone(), node.type_id()));
            }
        }
        let children: Vec<NodeRef<'_>> = node.children().collect();
        for (child_index, child) in children.iter().enumerate() {
            let depth: usize = bound.len();
            bound.extend(Self::bindings_for_child(node, &children, child_index));
            Self::collect_free(*child, bound, free);
            bound.truncate(depth);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Tree;
    use crate::scope::{Binding, Scope};
    use crate::test_support::Candidates;
    use carbide_ast::{
        AstBuffer, BinaryOperator, LiteralValue, MatchPattern, NodeSpec, Operator, PatternConstructor, VariableName,
    };
    use carbide_types::{EnumDef, TypeId, TypeRegistry, VariantDef, VariantIndex};

    /// `(let y 1.0 (+ x y))`: nodes 0 value, 1 `x`, 2 `y`, 3 sum, 4 let.
    fn let_tree() -> AstBuffer {
        Candidates::tree(vec![
            NodeSpec::literal(LiteralValue::F64(1.0)),
            NodeSpec::variable("x", TypeId::F64),
            NodeSpec::variable("y", TypeId::F64),
            NodeSpec::operator_call(Operator::Binary(BinaryOperator::Add), TypeId::F64),
            NodeSpec::local_let("y", TypeId::F64),
        ])
    }

    fn root_scope() -> Scope {
        Scope::new(vec![Binding::new("x", TypeId::F64)])
    }

    #[test]
    fn test_a_let_binds_only_in_its_body() {
        let tree: AstBuffer = let_tree();
        let at_value: Scope = Tree::scope_at(&tree, Candidates::node(&tree, 0), &root_scope()).unwrap();
        assert_eq!(at_value, root_scope());
        let at_root: Scope = Tree::scope_at(&tree, Candidates::node(&tree, 4), &root_scope()).unwrap();
        assert_eq!(at_root, root_scope());
        let at_body_leaf: Scope = Tree::scope_at(&tree, Candidates::node(&tree, 2), &root_scope()).unwrap();
        assert_eq!(
            at_body_leaf,
            Scope::new(vec![Binding::new("x", TypeId::F64), Binding::new("y", TypeId::F64)])
        );
        let other: AstBuffer = let_tree();
        assert_eq!(Tree::scope_at(&tree, other.root(), &root_scope()), None);
    }

    #[test]
    fn test_free_variables_exclude_what_the_subtree_binds() {
        let tree: AstBuffer = let_tree();
        let free_in_whole: Vec<Binding> = Tree::free_variables(Candidates::node(&tree, 4));
        assert_eq!(free_in_whole, vec![Binding::new("x", TypeId::F64)]);
        let free_in_body: Vec<Binding> = Tree::free_variables(Candidates::node(&tree, 3));
        assert_eq!(
            free_in_body,
            vec![Binding::new("x", TypeId::F64), Binding::new("y", TypeId::F64)]
        );
        assert!(Tree::free_variables(Candidates::node(&tree, 0)).is_empty());
    }

    /// The first type that a new registry defines, which is the same one every time.
    fn shape_type_id() -> TypeId {
        TypeRegistry::new()
            .register_enum(EnumDef::new(
                "Shape",
                vec![VariantDef::new("Circle", vec![TypeId::F64])],
            ))
            .unwrap()
    }

    /// `(match scrutinee ((Shape::Circle radius) body))` and a second arm that binds a whole value:
    /// nodes 0 scrutinee, 1 `radius`, 2 `other`, 3 match.
    fn match_tree() -> AstBuffer {
        let shape: TypeId = shape_type_id();
        let patterns: Vec<MatchPattern> = vec![
            MatchPattern::Constructor {
                constructor: PatternConstructor::Variant {
                    enum_type_id: shape,
                    variant_index: VariantIndex::for_test(0),
                },
                fields: vec![MatchPattern::Binding {
                    variable_name: VariableName::new("radius"),
                    type_id: TypeId::F64,
                }],
            },
            MatchPattern::Binding {
                variable_name: VariableName::new("other"),
                type_id: shape,
            },
        ];
        Candidates::tree(vec![
            NodeSpec::variable("shape", shape),
            NodeSpec::variable("radius", TypeId::F64),
            NodeSpec::literal(LiteralValue::F64(0.0)),
            NodeSpec::match_expression(patterns, TypeId::F64),
        ])
    }

    #[test]
    fn test_a_match_arm_sees_the_variables_of_its_own_pattern() {
        let tree: AstBuffer = match_tree();
        let base: Scope = Scope::new(vec![Binding::new("shape", shape_type_id())]);
        assert_eq!(Tree::scope_at(&tree, Candidates::node(&tree, 0), &base).unwrap(), base);
        let first_arm: Scope = Tree::scope_at(&tree, Candidates::node(&tree, 1), &base).unwrap();
        assert_eq!(first_arm.resolve(&VariableName::new("radius")), Some(TypeId::F64));
        assert_eq!(first_arm.resolve(&VariableName::new("other")), None);
        let second_arm: Scope = Tree::scope_at(&tree, Candidates::node(&tree, 2), &base).unwrap();
        assert_eq!(second_arm.resolve(&VariableName::new("other")), Some(shape_type_id()));
        assert_eq!(second_arm.resolve(&VariableName::new("radius")), None);
        let free: Vec<Binding> = Tree::free_variables(Candidates::node(&tree, 3));
        assert_eq!(free, vec![Binding::new("shape", shape_type_id())]);
    }
}

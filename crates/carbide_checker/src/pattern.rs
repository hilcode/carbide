use crate::constructor::Constructor;
use crate::error::{CheckError, CheckErrorKind};
use crate::lookup::TypeLookup;
use carbide_ast::{MatchPattern, MatchPatternBuilder, MatchPatternSpec, VariableName};
use carbide_parser::{ConstructorName, Pattern, PatternKind, PatternNode};
use carbide_types::{Arity, OptionVariant, PartList, Span, TypeId, TypeKind, VacantPart};

/// Work that remains when checking a pattern.
enum Task<'tree> {
    /// Check a node against the type that it has to match.
    Check(PatternNode<'tree>, TypeId),
    /// Add a node whose parts have been added.
    Emit(MatchPatternSpec),
}

/// A pattern that has been checked against the type it matches, with the variables it binds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CheckedPattern {
    pattern: MatchPattern,
    bindings: Vec<(VariableName, TypeId)>,
}

impl CheckedPattern {
    pub(crate) fn into_parts(self) -> (MatchPattern, Vec<(VariableName, TypeId)>) {
        (self.pattern, self.bindings)
    }
}

/// Checks the patterns of `match` arms.
pub(crate) struct PatternChecker<'context, IsDefined> {
    lookup: TypeLookup<'context>,
    /// Whether a variable of this name exists outside of the pattern.
    is_defined: IsDefined,
    bindings: PartList<VariableName, (VariableName, TypeId)>,
}

impl<'context, IsDefined: Fn(&VariableName) -> bool> PatternChecker<'context, IsDefined> {
    /// Checks that `pattern` matches values of the type `matched_type_id`, and that it binds no variable twice or
    /// one that `is_defined` already.
    pub(crate) fn check(
        lookup: TypeLookup<'context>,
        is_defined: IsDefined,
        pattern: &Pattern,
        matched_type_id: TypeId,
    ) -> Result<CheckedPattern, CheckError> {
        let mut checker: Self = Self {
            lookup,
            is_defined,
            bindings: PartList::default(),
        };
        let mut builder: MatchPatternBuilder = MatchPatternBuilder::new();
        let mut pending: Vec<Task<'_>> = vec![Task::Check(pattern.root(), matched_type_id)];
        while let Some(task) = pending.pop() {
            match task {
                Task::Emit(spec) => builder = builder.push(spec),
                Task::Check(node, type_id) => checker.check_node(node, type_id, &mut pending)?,
            }
        }
        Ok(CheckedPattern {
            pattern: builder
                .finish()
                .expect("every node takes exactly the nodes pushed for its parts"),
            bindings: checker.bindings.finish(),
        })
    }

    /// Checks one node, and leaves its parts and the node itself on `pending`.
    fn check_node<'tree>(
        &mut self,
        node: PatternNode<'tree>,
        matched_type_id: TypeId,
        pending: &mut Vec<Task<'tree>>,
    ) -> Result<(), CheckError> {
        let span: Span = node.span();
        match node.kind() {
            PatternKind::Binding(name) => {
                self.bind(name, matched_type_id, span)?;
                pending.push(Task::Emit(MatchPatternSpec::binding(name.clone(), matched_type_id)));
            }
            PatternKind::Constructor { constructor } => {
                let resolved: Constructor = self
                    .resolve(constructor.item(), matched_type_id)
                    .map_err(|kind: CheckErrorKind| kind.at(constructor.span()))?;
                self.lookup.expect_type(resolved.type_id(), matched_type_id, span)?;
                let parts: Vec<PatternNode<'tree>> = node.children().collect();
                let part_count: Arity = Arity::of(parts.len());
                if part_count != resolved.arity() {
                    let kind: CheckErrorKind = CheckErrorKind::SubPatternCount {
                        constructor: resolved.name().clone(),
                        expected: resolved.arity(),
                        found: part_count,
                    };
                    return Err(kind.at(span));
                }
                pending.push(Task::Emit(MatchPatternSpec::constructor(
                    resolved.kind(),
                    matched_type_id,
                    part_count,
                )));
                // Last first, so that the parts are checked from left to right.
                pending.extend(
                    parts
                        .into_iter()
                        .zip(resolved.part_type_ids())
                        .rev()
                        .map(|(part, &part_type_id): (PatternNode<'tree>, &TypeId)| Task::Check(part, part_type_id)),
                );
            }
        }
        Ok(())
    }

    /// The constructor that `name` stands for in a pattern that matches values of the type `matched_type_id`. Which
    /// `Option` type a variant of `Option` belongs to is only known from that type.
    fn resolve(&self, name: &ConstructorName, matched_type_id: TypeId) -> Result<Constructor, CheckErrorKind> {
        let Some(variant): Option<OptionVariant> = name.option_variant() else {
            return Constructor::resolve(self.lookup, name);
        };
        let TypeKind::Option(element_type_id) = *self.lookup.kind_of(matched_type_id) else {
            return Err(CheckErrorKind::NotAnOption {
                constructor: name.clone(),
                found: self.lookup.spell(matched_type_id),
            });
        };
        Ok(Constructor::option(matched_type_id, element_type_id, variant))
    }

    fn bind(&mut self, name: &VariableName, type_id: TypeId, span: Span) -> Result<(), CheckError> {
        let vacant_binding: Option<VacantPart<'_, VariableName, (VariableName, TypeId)>> =
            self.bindings.vacant(name.clone()).filter(|_| !(self.is_defined)(name));
        let Some(vacant_binding): Option<VacantPart<'_, VariableName, (VariableName, TypeId)>> = vacant_binding else {
            return Err(CheckErrorKind::VariableAlreadyDefined(name.clone()).at(span));
        };
        vacant_binding.fill(|name: VariableName| (name, type_id));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::checker::Checker;
    use crate::module::Module;
    use carbide_ast::{MatchPattern, MatchPatternKind, MatchPatternRef, NodeKind, NodeRef};
    use std::fmt::Write;

    const TYPES: &str = "(new-type Id Int32) (struct Pair (a Id) (b Bool)) (enum Shape (Circle Int32) (Point))\n";

    #[test]
    fn test_nested_patterns_are_typed() {
        let module: Module = Checker::accept(&format!(
            "{TYPES}(function f ((p Pair)) Int32 (match p ((Pair (Id x) y) x)))"
        ));
        let patterns: &[MatchPattern] = module.functions()[0]
            .body()
            .node_refs()
            .find_map(|node: NodeRef<'_>| match node.kind() {
                NodeKind::Match(patterns) => Some(patterns.as_slice()),
                _ => None,
            })
            .unwrap();
        assert_eq!(patterns.len(), 1);
        let pattern: &MatchPattern = &patterns[0];
        let parts: Vec<MatchPatternRef<'_>> = pattern.root().children().collect();
        assert_eq!(pattern.root().type_id(), module.defined_type_ids()[1]);
        assert_eq!(parts[0].type_id(), module.defined_type_ids()[0]);
        let inner: MatchPatternRef<'_> = parts[0].children().next().unwrap();
        assert!(matches!(inner.kind(), MatchPatternKind::Binding(name) if name.as_str() == "x"));
        assert!(matches!(parts[1].kind(), MatchPatternKind::Binding(name) if name.as_str() == "y"));
    }

    #[test]
    fn test_invalid_patterns() {
        // The pattern starts in column 40.
        for (pattern, column, message) in [
            ("(Id x)", 40, "Expected type `Pair`, found `Id`"),
            ("(Missing x)", 41, "Constructor `Missing` is not defined at this point"),
            (
                "(Pair x)",
                40,
                "Wrong number of sub-patterns for `Pair`: expected 2, found 1",
            ),
            (
                "(Pair x x)",
                48,
                "Variable `x` is already defined, and a name cannot be defined twice at once",
            ),
            (
                "(Pair x p)",
                48,
                "Variable `p` is already defined, and a name cannot be defined twice at once",
            ),
            ("(Pair x (Id y))", 48, "Expected type `Bool`, found `Id`"),
        ] {
            let source: String = format!("{TYPES}(function f ((p Pair)) Int32 (match p ({pattern} 1i32)))");
            assert_eq!(Checker::reject(&source), format!("2:{column}: {message}"));
        }
    }

    #[test]
    fn test_deeply_nested_pattern() {
        const DEPTH: usize = 100_000;
        let mut source: String = String::from("(new-type W0 Int32)");
        for level in 1..DEPTH {
            write!(source, "(new-type W{level} W{})", level - 1).unwrap();
        }
        let opened: String = (0..DEPTH).rev().map(|level: usize| format!("(W{level} ")).collect();
        let closed: String = ")".repeat(DEPTH);
        write!(
            source,
            "(function f ((w W{})) Int32 (match w ({opened}x{closed} x)))",
            DEPTH - 1
        )
        .unwrap();
        Checker::accept(&source);
    }
}

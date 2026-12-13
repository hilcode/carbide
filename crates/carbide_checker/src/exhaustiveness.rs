use crate::constructor::ResolvedConstructor;
use crate::type_lookup::TypeLookup;
use carbide_ast::{MatchPattern, PatternConstructor};
use carbide_types::TypeId;

/// One column of a row of patterns: `None` matches every value.
type Cell<'pattern> = Option<&'pattern MatchPattern>;

/// An example of values that no pattern matches.
#[derive(Debug, Clone, PartialEq)]
enum Witness {
    Anything,
    Constructed {
        constructor_name: String,
        fields: Vec<Witness>,
    },
}

/// Decides whether the arms of a `match` cover every value of the type that is matched.
pub(crate) struct Exhaustiveness<'registry> {
    lookup: TypeLookup<'registry>,
}

impl<'registry> Exhaustiveness<'registry> {
    pub(crate) const fn new(lookup: TypeLookup<'registry>) -> Self {
        Self { lookup }
    }

    /// An example of a value of type `matched_type_id` that none of `patterns` matches, written as a pattern, or
    /// `None` if they match every value.
    pub(crate) fn find_uncovered(&self, patterns: &[&MatchPattern], matched_type_id: TypeId) -> Option<String> {
        let rows: Vec<Vec<Cell>> = patterns
            .iter()
            .map(|&pattern: &&MatchPattern| vec![Self::cell(pattern)])
            .collect();
        let witnesses: Vec<Witness> = self.uncovered_values(&rows, &[matched_type_id])?;
        Some(Self::render(&witnesses[0]))
    }

    fn cell(pattern: &MatchPattern) -> Cell<'_> {
        match pattern {
            MatchPattern::Binding { .. } => None,
            MatchPattern::Constructor { .. } => Some(pattern),
        }
    }

    /// One example value per column of `column_type_ids` such that no row matches the examples together, or
    /// `None` if the rows match every combination of values.
    fn uncovered_values(&self, rows: &[Vec<Cell>], column_type_ids: &[TypeId]) -> Option<Vec<Witness>> {
        let Some((&first_type_id, remaining_type_ids)) = column_type_ids.split_first() else {
            return rows.is_empty().then(Vec::new);
        };
        let constructors: Vec<ResolvedConstructor> = ResolvedConstructor::all_of_type(self.lookup, first_type_id);
        let used: Vec<PatternConstructor> = rows
            .iter()
            .filter_map(|row: &Vec<Cell>| Self::used_constructor(row))
            .collect();
        let covers_every_constructor: bool = !constructors.is_empty()
            && constructors
                .iter()
                .all(|candidate: &ResolvedConstructor| used.contains(&candidate.constructor()));
        if covers_every_constructor {
            self.uncovered_within_constructors(rows, &constructors, remaining_type_ids)
        } else {
            self.uncovered_by_default(rows, &constructors, &used, remaining_type_ids)
        }
    }

    fn used_constructor(row: &[Cell]) -> Option<PatternConstructor> {
        match row[0] {
            Some(MatchPattern::Constructor { constructor, .. }) => Some(*constructor),
            _ => None,
        }
    }

    /// Every constructor of the first column is matched by some row, so look at each one's parts.
    fn uncovered_within_constructors(
        &self,
        rows: &[Vec<Cell>],
        constructors: &[ResolvedConstructor],
        remaining_type_ids: &[TypeId],
    ) -> Option<Vec<Witness>> {
        constructors.iter().find_map(|candidate: &ResolvedConstructor| {
            let part_count: usize = candidate.part_type_ids().len();
            let specialized: Vec<Vec<Cell>> = rows
                .iter()
                .filter_map(|row: &Vec<Cell>| Self::specialize(row, candidate.constructor(), part_count))
                .collect();
            let column_type_ids: Vec<TypeId> = [candidate.part_type_ids(), remaining_type_ids].concat();
            let mut witnesses: Vec<Witness> = self.uncovered_values(&specialized, &column_type_ids)?;
            let rest: Vec<Witness> = witnesses.split_off(part_count);
            let constructed: Witness = Witness::Constructed {
                constructor_name: candidate.display_name().to_string(),
                fields: witnesses,
            };
            Some([vec![constructed], rest].concat())
        })
    }

    /// Some constructor, or every value of a type that patterns cannot take apart, is not matched by the first
    /// column, so only the rows that match anything can cover it.
    fn uncovered_by_default(
        &self,
        rows: &[Vec<Cell>],
        constructors: &[ResolvedConstructor],
        used: &[PatternConstructor],
        remaining_type_ids: &[TypeId],
    ) -> Option<Vec<Witness>> {
        let default_rows: Vec<Vec<Cell>> = rows
            .iter()
            .filter(|row: &&Vec<Cell>| row[0].is_none())
            .map(|row: &Vec<Cell>| row[1..].to_vec())
            .collect();
        let rest: Vec<Witness> = self.uncovered_values(&default_rows, remaining_type_ids)?;
        let first: Witness = constructors
            .iter()
            .find(|candidate: &&ResolvedConstructor| !used.contains(&candidate.constructor()))
            .filter(|_| !used.is_empty())
            .map_or(Witness::Anything, |candidate: &ResolvedConstructor| {
                Witness::Constructed {
                    constructor_name: candidate.display_name().to_string(),
                    fields: vec![Witness::Anything; candidate.part_type_ids().len()],
                }
            });
        Some([vec![first], rest].concat())
    }

    /// The row that remains of `row` once it is known that the first value was built by `constructor`, or `None`
    /// if the row cannot match such a value.
    fn specialize<'pattern>(
        row: &[Cell<'pattern>],
        constructor: PatternConstructor,
        part_count: usize,
    ) -> Option<Vec<Cell<'pattern>>> {
        let parts: Vec<Cell<'pattern>> = match row[0] {
            None => vec![None; part_count],
            Some(MatchPattern::Constructor {
                constructor: row_constructor,
                fields,
            }) if *row_constructor == constructor => fields.iter().map(Self::cell).collect(),
            Some(_) => return None,
        };
        Some([parts, row[1..].to_vec()].concat())
    }

    fn render(witness: &Witness) -> String {
        match witness {
            Witness::Anything => "_".to_string(),
            Witness::Constructed {
                constructor_name,
                fields,
            } if fields.is_empty() => constructor_name.clone(),
            Witness::Constructed {
                constructor_name,
                fields,
            } => {
                let parts: Vec<String> = fields.iter().map(Self::render).collect();
                format!("({constructor_name} {})", parts.join(" "))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Exhaustiveness;
    use crate::pattern::PatternChecker;
    use crate::test_support::{pattern, TypeFixture};
    use carbide_ast::MatchPattern;
    use carbide_types::TypeId;
    use std::collections::{HashMap, HashSet};

    /// The example of an uncovered value for arms matching `type_name`, or `None` when the arms are exhaustive.
    fn uncovered(type_name: &str, patterns: &[&str]) -> Option<String> {
        let fixture: TypeFixture = TypeFixture::new(
            "(struct Unit) (struct Pair (left Flag) (right Flag)) (new-type Wrapper Flag) (new-type Nested Wrapper) \
             (enum Flag (Up) (Down)) (enum Shape (Circle Float64) (Dot) (Corner Pair)) (enum Never)",
        );
        let matched_type_id: TypeId = fixture.type_id(type_name);
        let checked: Vec<MatchPattern> = patterns
            .iter()
            .map(|text: &&str| {
                PatternChecker::check(
                    fixture.lookup(),
                    &HashMap::new(),
                    &HashSet::new(),
                    &pattern(text),
                    matched_type_id,
                )
                .unwrap()
                .pattern()
                .clone()
            })
            .collect();
        let references: Vec<&MatchPattern> = checked.iter().collect();
        Exhaustiveness::new(fixture.lookup()).find_uncovered(&references, matched_type_id)
    }

    #[test]
    fn test_no_arms_cover_nothing() {
        assert_eq!(uncovered("Flag", &[]), Some("_".to_string()));
        assert_eq!(uncovered("Float64", &[]), Some("_".to_string()));
        assert_eq!(uncovered("Never", &[]), Some("_".to_string()));
    }

    #[test]
    fn test_binding_covers_everything() {
        assert_eq!(uncovered("Float64", &["value"]), None);
        assert_eq!(uncovered("Shape", &["anything"]), None);
        assert_eq!(uncovered("Never", &["anything"]), None);
    }

    #[test]
    fn test_enum_needs_every_variant() {
        assert_eq!(uncovered("Flag", &["Flag::Up", "Flag::Down"]), None);
        assert_eq!(uncovered("Flag", &["Flag::Up"]), Some("Flag::Down".to_string()));
        assert_eq!(uncovered("Flag", &["Flag::Down"]), Some("Flag::Up".to_string()));
        assert_eq!(uncovered("Flag", &["Flag::Up", "other"]), None);
    }

    #[test]
    fn test_catch_all_arm_after_every_constructor() {
        assert_eq!(uncovered("Flag", &["Flag::Up", "Flag::Down", "other"]), None);
        assert_eq!(uncovered("Pair", &["(Pair Flag::Up Flag::Up)", "other"]), None);
    }

    #[test]
    fn test_witness_shows_payload_as_wildcards() {
        assert_eq!(
            uncovered("Shape", &["Shape::Dot"]),
            Some("(Shape::Circle _)".to_string())
        );
        assert_eq!(
            uncovered("Shape", &["Shape::Dot", "(Shape::Circle radius)"]),
            Some("(Shape::Corner _)".to_string())
        );
    }

    #[test]
    fn test_struct_with_zero_and_many_fields() {
        assert_eq!(uncovered("Unit", &["Unit"]), None);
        assert_eq!(uncovered("Pair", &["(Pair left right)"]), None);
        assert_eq!(
            uncovered("Pair", &["(Pair Flag::Up right)"]),
            Some("(Pair Flag::Down _)".to_string())
        );
    }

    #[test]
    fn test_nested_patterns_must_cover_every_combination() {
        let both: [&str; 4] = [
            "(Pair Flag::Up Flag::Up)",
            "(Pair Flag::Up Flag::Down)",
            "(Pair Flag::Down Flag::Up)",
            "(Pair Flag::Down Flag::Down)",
        ];
        assert_eq!(uncovered("Pair", &both), None);
        assert_eq!(
            uncovered("Pair", &both[..3]),
            Some("(Pair Flag::Down Flag::Down)".to_string())
        );
        assert_eq!(
            uncovered("Pair", &["(Pair Flag::Up _x)", "(Pair _y Flag::Up)"]),
            Some("(Pair Flag::Down Flag::Down)".to_string())
        );
        assert_eq!(
            uncovered("Pair", &["(Pair Flag::Up other)", "(Pair Flag::Down other)"]),
            None
        );
    }

    #[test]
    fn test_nested_enum_payloads() {
        let arms: [&str; 3] = [
            "Shape::Dot",
            "(Shape::Circle radius)",
            "(Shape::Corner (Pair left right))",
        ];
        assert_eq!(uncovered("Shape", &arms), None);
        assert_eq!(
            uncovered(
                "Shape",
                &[
                    "Shape::Dot",
                    "(Shape::Circle radius)",
                    "(Shape::Corner (Pair Flag::Up right))"
                ]
            ),
            Some("(Shape::Corner (Pair Flag::Down _))".to_string())
        );
    }

    #[test]
    fn test_new_types_are_taken_apart_level_by_level() {
        assert_eq!(uncovered("Wrapper", &["(Wrapper flag)"]), None);
        assert_eq!(
            uncovered("Wrapper", &["(Wrapper Flag::Up)"]),
            Some("(Wrapper Flag::Down)".to_string())
        );
        assert_eq!(
            uncovered(
                "Nested",
                &["(Nested (Wrapper Flag::Up))", "(Nested (Wrapper Flag::Down))"]
            ),
            None
        );
        assert_eq!(
            uncovered("Nested", &["(Nested (Wrapper Flag::Up))"]),
            Some("(Nested (Wrapper Flag::Down))".to_string())
        );
    }
}

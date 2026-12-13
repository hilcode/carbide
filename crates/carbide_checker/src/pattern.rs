use crate::constructor::ResolvedConstructor;
use crate::error::{CheckError, CheckErrorKind};
use crate::type_lookup::TypeLookup;
use carbide_ast::{MatchPattern, VariableName};
use carbide_parser::{ConstructorName, Pattern, PatternKind, Span, Spanned};
use carbide_types::TypeId;
use std::collections::{HashMap, HashSet};

/// A pattern that has been checked against the type it matches, with the variables it binds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CheckedPattern {
    pattern: MatchPattern,
    bindings: Vec<(VariableName, TypeId)>,
}

impl CheckedPattern {
    pub(crate) fn pattern(&self) -> &MatchPattern {
        &self.pattern
    }

    /// The variables that the pattern binds, in the order they are written.
    pub(crate) fn bindings(&self) -> &[(VariableName, TypeId)] {
        &self.bindings
    }
}

/// Checks the patterns of `match` arms.
pub(crate) struct PatternChecker<'context> {
    lookup: TypeLookup<'context>,
    scope: &'context HashMap<VariableName, TypeId>,
    reserved: &'context HashSet<VariableName>,
    bindings: Vec<(VariableName, TypeId)>,
}

impl<'context> PatternChecker<'context> {
    /// Checks that `pattern` matches values of type `matched_type_id` and binds no variable that is in `scope` or
    /// `reserved`.
    pub(crate) fn check(
        lookup: TypeLookup<'context>,
        scope: &'context HashMap<VariableName, TypeId>,
        reserved: &'context HashSet<VariableName>,
        pattern: &Pattern,
        matched_type_id: TypeId,
    ) -> Result<CheckedPattern, CheckError> {
        let mut checker: Self = Self {
            lookup,
            scope,
            reserved,
            bindings: Vec::new(),
        };
        let checked: MatchPattern = checker.check_pattern(pattern, matched_type_id)?;
        Ok(CheckedPattern {
            pattern: checked,
            bindings: checker.bindings,
        })
    }

    fn check_pattern(&mut self, pattern: &Pattern, matched_type_id: TypeId) -> Result<MatchPattern, CheckError> {
        match pattern.item() {
            PatternKind::Binding(name) => self.bind(name, matched_type_id, pattern.span()),
            PatternKind::Constructor { constructor, fields } => {
                self.check_constructor(pattern, constructor, fields, matched_type_id)
            }
        }
    }

    fn bind(&mut self, name: &VariableName, type_id: TypeId, span: Span) -> Result<MatchPattern, CheckError> {
        let already_bound: bool = self
            .bindings
            .iter()
            .any(|(bound_name, _): &(VariableName, TypeId)| bound_name == name);
        if already_bound || self.scope.contains_key(name) || self.reserved.contains(name) {
            return Err(CheckError::new(
                CheckErrorKind::VariableAlreadyDefined(name.clone()),
                span,
            ));
        }
        self.bindings.push((name.clone(), type_id));
        Ok(MatchPattern::Binding {
            variable_name: name.clone(),
            type_id,
        })
    }

    fn check_constructor(
        &mut self,
        pattern: &Pattern,
        constructor: &Spanned<ConstructorName>,
        fields: &[Pattern],
        matched_type_id: TypeId,
    ) -> Result<MatchPattern, CheckError> {
        let resolved: ResolvedConstructor =
            ResolvedConstructor::resolve_in_pattern(self.lookup, constructor.item(), matched_type_id)
                .map_err(|kind: CheckErrorKind| CheckError::new(kind, constructor.span()))?;
        let constructed_type_id: TypeId = resolved.constructor().type_id();
        if constructed_type_id != matched_type_id {
            let kind: CheckErrorKind = self.lookup.mismatch(matched_type_id, constructed_type_id);
            return Err(CheckError::new(kind, pattern.span()));
        }
        CheckError::require_argument_count(
            resolved.display_name(),
            resolved.part_type_ids().len(),
            fields.len(),
            pattern.span(),
        )?;
        let mut checked_fields: Vec<MatchPattern> = Vec::new();
        for (field, &field_type_id) in fields.iter().zip(resolved.part_type_ids()) {
            checked_fields.push(self.check_pattern(field, field_type_id)?);
        }
        Ok(MatchPattern::Constructor {
            constructor: resolved.constructor(),
            fields: checked_fields,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{CheckedPattern, PatternChecker};
    use crate::error::{CheckError, CheckErrorKind};
    use crate::test_support::{pattern, TypeFixture};
    use carbide_ast::{MatchPattern, PatternConstructor, VariableName};
    use carbide_types::TypeId;
    use smol_str::SmolStr;
    use std::collections::{HashMap, HashSet};

    fn fixture() -> TypeFixture {
        TypeFixture::new(
            "(struct Point (x Float64) (y Float64)) (new-type Meters Float64) (new-type Distance Meters) \
             (enum Shape (Circle Float64) (Dot) (Corner Point))",
        )
    }

    fn check_in_scope(
        text: &str,
        type_name: &str,
        scope: &HashMap<VariableName, TypeId>,
    ) -> Result<CheckedPattern, CheckError> {
        let fixture: TypeFixture = fixture();
        PatternChecker::check(
            fixture.lookup(),
            scope,
            &HashSet::new(),
            &pattern(text),
            fixture.type_id(type_name),
        )
    }

    fn check(text: &str, type_name: &str) -> Result<CheckedPattern, CheckError> {
        check_in_scope(text, type_name, &HashMap::new())
    }

    fn error_kind(text: &str, type_name: &str) -> CheckErrorKind {
        check(text, type_name).unwrap_err().kind().clone()
    }

    #[test]
    fn test_binding_binds_the_matched_type() {
        let checked: CheckedPattern = check("radius", "Float64").unwrap();
        assert_eq!(
            checked.pattern(),
            &MatchPattern::Binding {
                variable_name: "radius".into(),
                type_id: TypeId::F64
            }
        );
        assert_eq!(checked.bindings(), &[("radius".into(), TypeId::F64)]);
    }

    #[test]
    fn test_constructors_with_zero_one_and_many_fields() {
        let dot: CheckedPattern = check("Shape::Dot", "Shape").unwrap();
        assert!(dot.bindings().is_empty());
        let circle: CheckedPattern = check("(Shape::Circle radius)", "Shape").unwrap();
        assert_eq!(circle.bindings().len(), 1);
        let point: CheckedPattern = check("(Point px py)", "Point").unwrap();
        let names: Vec<&str> = point.bindings().iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, vec!["px", "py"]);
    }

    #[test]
    fn test_nested_patterns() {
        let checked: CheckedPattern = check("(Shape::Corner (Point px py))", "Shape").unwrap();
        assert!(matches!(
            checked.pattern(),
            MatchPattern::Constructor { fields, .. }
                if matches!(
                    fields[0],
                    MatchPattern::Constructor { constructor: PatternConstructor::Struct { .. }, .. }
                )
        ));
        let distance: CheckedPattern = check("(Distance (Meters raw))", "Distance").unwrap();
        assert_eq!(distance.bindings(), &[("raw".into(), TypeId::F64)]);
    }

    #[test]
    fn test_constructor_must_build_the_matched_type() {
        let mismatch: CheckErrorKind = CheckErrorKind::TypeMismatch {
            expected: SmolStr::new("Shape"),
            found: SmolStr::new("Point"),
        };
        assert_eq!(error_kind("(Point px py)", "Shape"), mismatch);
        assert_eq!(
            error_kind("(Shape::Corner point)", "Float64"),
            CheckErrorKind::TypeMismatch {
                expected: SmolStr::new("Float64"),
                found: SmolStr::new("Shape"),
            }
        );
        assert_eq!(
            error_kind("(Shape::Corner (Meters raw))", "Shape"),
            CheckErrorKind::TypeMismatch {
                expected: SmolStr::new("Point"),
                found: SmolStr::new("Meters"),
            }
        );
    }

    #[test]
    fn test_constructor_field_count() {
        let wrong: fn(&str, usize, usize) -> CheckErrorKind =
            |callee: &str, expected: usize, found: usize| CheckErrorKind::ArgumentCount {
                callee: SmolStr::new(callee),
                expected,
                found,
            };
        assert_eq!(error_kind("(Shape::Dot extra)", "Shape"), wrong("Shape::Dot", 0, 1));
        assert_eq!(error_kind("Shape::Circle", "Shape"), wrong("Shape::Circle", 1, 0));
        assert_eq!(error_kind("(Point px)", "Point"), wrong("Point", 2, 1));
    }

    #[test]
    fn test_unknown_constructor() {
        assert_eq!(
            error_kind("Missing", "Shape"),
            CheckErrorKind::UnknownConstructor(SmolStr::new("Missing"))
        );
    }

    #[test]
    fn test_variable_cannot_be_bound_twice() {
        let twice: CheckErrorKind = CheckErrorKind::VariableAlreadyDefined("px".into());
        assert_eq!(error_kind("(Point px px)", "Point"), twice);
        let mut scope: HashMap<VariableName, TypeId> = HashMap::new();
        scope.insert("px".into(), TypeId::BOOL);
        let error: CheckError = check_in_scope("(Point px py)", "Point", &scope).unwrap_err();
        assert_eq!(error.kind(), &twice);
    }
}

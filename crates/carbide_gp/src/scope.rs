use carbide_ast::VariableName;
use carbide_types::TypeId;

/// A variable that is visible somewhere in an expression, with its type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    name: VariableName,
    type_id: TypeId,
}

impl Binding {
    pub fn new(name: impl Into<VariableName>, type_id: TypeId) -> Self {
        Self {
            name: name.into(),
            type_id,
        }
    }

    #[must_use]
    pub fn name(&self) -> &VariableName {
        &self.name
    }

    #[must_use]
    pub fn type_id(&self) -> TypeId {
        self.type_id
    }
}

/// The variables that are visible at one place in an expression. A later binding hides an earlier one of the same
/// name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scope {
    bindings: Vec<Binding>,
}

impl Scope {
    #[must_use]
    pub fn new(bindings: Vec<Binding>) -> Self {
        Self { bindings }
    }

    #[must_use]
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    pub(crate) fn len(&self) -> usize {
        self.bindings.len()
    }

    pub(crate) fn extend(&mut self, bindings: Vec<Binding>) {
        self.bindings.extend(bindings);
    }

    pub(crate) fn truncate(&mut self, length: usize) {
        self.bindings.truncate(length);
    }

    /// The type of the variable that `name` refers to here, if there is one.
    #[must_use]
    pub fn resolve(&self, name: &VariableName) -> Option<TypeId> {
        self.bindings
            .iter()
            .rev()
            .find(|binding: &&Binding| binding.name() == name)
            .map(Binding::type_id)
    }

    /// Whether every one of `needed` refers to a variable of the same type here.
    #[must_use]
    pub fn provides(&self, needed: &[Binding]) -> bool {
        needed
            .iter()
            .all(|binding: &Binding| self.resolve(binding.name()) == Some(binding.type_id()))
    }
}

#[cfg(test)]
mod tests {
    use super::{Binding, Scope};
    use carbide_ast::VariableName;
    use carbide_types::TypeId;

    #[test]
    fn test_a_later_binding_hides_an_earlier_one() {
        let scope: Scope = Scope::new(vec![
            Binding::new("x", TypeId::F64),
            Binding::new("y", TypeId::BOOL),
            Binding::new("x", TypeId::I32),
        ]);
        assert_eq!(scope.resolve(&VariableName::new("x")), Some(TypeId::I32));
        assert_eq!(scope.resolve(&VariableName::new("y")), Some(TypeId::BOOL));
        assert_eq!(scope.resolve(&VariableName::new("z")), None);
        assert_eq!(scope.bindings().len(), 3);
    }

    #[test]
    fn test_provides_needs_every_variable_with_its_type() {
        let scope: Scope = Scope::new(vec![Binding::new("x", TypeId::F64), Binding::new("y", TypeId::BOOL)]);
        assert!(scope.provides(&[]));
        assert!(scope.provides(&[Binding::new("x", TypeId::F64)]));
        assert!(scope.provides(&[Binding::new("y", TypeId::BOOL), Binding::new("x", TypeId::F64)]));
        assert!(!scope.provides(&[Binding::new("x", TypeId::I32)]));
        assert!(!scope.provides(&[Binding::new("x", TypeId::F64), Binding::new("z", TypeId::F64)]));
        assert!(Scope::default().provides(&[]));
        assert!(!Scope::default().provides(&[Binding::new("x", TypeId::F64)]));
    }

    #[test]
    fn test_scopes_grow_and_shrink() {
        let mut scope: Scope = Scope::default();
        assert_eq!(scope.len(), 0);
        scope.extend(vec![Binding::new("a", TypeId::U8), Binding::new("b", TypeId::U8)]);
        assert_eq!(scope.len(), 2);
        scope.truncate(1);
        assert_eq!(scope.resolve(&VariableName::new("a")), Some(TypeId::U8));
        assert_eq!(scope.resolve(&VariableName::new("b")), None);
    }
}

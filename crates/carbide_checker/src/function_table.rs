use crate::error::{CheckError, CheckErrorKind};
use crate::type_lookup::TypeLookup;
use carbide_ast::{Builtin, FunctionName, ParameterDefinition, VariableName};
use carbide_parser::{Definition, FunctionDeclaration, Spanned, SyntaxTree};
use carbide_types::TypeId;
use std::collections::{HashMap, HashSet};

/// What a caller of a function needs to know about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FunctionSignature {
    parameters: Vec<ParameterDefinition>,
    return_type_id: TypeId,
}

impl FunctionSignature {
    pub(crate) fn parameters(&self) -> &[ParameterDefinition] {
        &self.parameters
    }

    pub(crate) const fn return_type_id(&self) -> TypeId {
        self.return_type_id
    }
}

/// The signatures of all functions of a program, so that functions may call each other regardless of order.
pub(crate) struct FunctionTable {
    signatures: HashMap<FunctionName, FunctionSignature>,
}

impl FunctionTable {
    /// The function definitions of `tree`, in source order.
    pub(crate) fn declarations(tree: &SyntaxTree) -> impl Iterator<Item = &FunctionDeclaration> {
        tree.definitions()
            .iter()
            .filter_map(|definition: &Spanned<Definition>| match definition.item() {
                Definition::Function(declaration) => Some(declaration),
                _ => None,
            })
    }

    /// Collects the signature of every function of `tree`, whose types must be registered already.
    pub(crate) fn collect(tree: &SyntaxTree, lookup: TypeLookup<'_>) -> Result<Self, CheckError> {
        let mut signatures: HashMap<FunctionName, FunctionSignature> = HashMap::new();
        for declaration in Self::declarations(tree) {
            let name: &Spanned<FunctionName> = declaration.name();
            if Builtin::from_name(name.item()).is_some() {
                let kind: CheckErrorKind = CheckErrorKind::BuiltinRedefinition(name.item().clone());
                return Err(CheckError::new(kind, name.span()));
            }
            let signature: FunctionSignature = Self::signature_of(declaration, lookup)?;
            if signatures.insert(name.item().clone(), signature).is_some() {
                let kind: CheckErrorKind = CheckErrorKind::DuplicateFunction(name.item().clone());
                return Err(CheckError::new(kind, name.span()));
            }
        }
        Ok(Self { signatures })
    }

    pub(crate) fn signature(&self, name: &FunctionName) -> Option<&FunctionSignature> {
        self.signatures.get(name)
    }

    fn signature_of(
        declaration: &FunctionDeclaration,
        lookup: TypeLookup<'_>,
    ) -> Result<FunctionSignature, CheckError> {
        let mut parameters: Vec<ParameterDefinition> = Vec::new();
        let mut seen: HashSet<&VariableName> = HashSet::new();
        for parameter in declaration.parameters() {
            if !seen.insert(parameter.name().item()) {
                let kind: CheckErrorKind = CheckErrorKind::DuplicateParameter {
                    function_name: declaration.name().item().clone(),
                    parameter_name: parameter.name().item().clone(),
                };
                return Err(CheckError::new(kind, parameter.name().span()));
            }
            let type_id: TypeId = lookup.resolve(parameter.declared_type())?;
            parameters.push(ParameterDefinition::new(parameter.name().item().clone(), type_id));
        }
        Ok(FunctionSignature {
            parameters,
            return_type_id: lookup.resolve(declaration.return_type())?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{FunctionSignature, FunctionTable};
    use crate::error::{CheckError, CheckErrorKind};
    use crate::test_support::TypeFixture;
    use carbide_ast::{FunctionName, ParameterDefinition};
    use carbide_parser::{FunctionDeclaration, SyntaxTree};
    use carbide_types::TypeId;
    use smol_str::SmolStr;

    fn collect(source: &str) -> Result<FunctionTable, CheckError> {
        let fixture: TypeFixture = TypeFixture::new("(struct Point)");
        FunctionTable::collect(&SyntaxTree::parse(source).unwrap(), fixture.lookup())
    }

    fn error_kind(source: &str) -> CheckErrorKind {
        collect(source).err().unwrap().kind().clone()
    }

    #[test]
    fn test_zero_one_and_many_functions() {
        let tree: SyntaxTree = SyntaxTree::parse("(struct Point)").unwrap();
        assert_eq!(FunctionTable::declarations(&tree).count(), 0);
        let source: &str = "(function one () Bool true) (function two ((a Bool) (b Int32)) Point (Point))";
        let tree: SyntaxTree = SyntaxTree::parse(source).unwrap();
        let names: Vec<&str> = FunctionTable::declarations(&tree)
            .map(|declaration: &FunctionDeclaration| declaration.name().item().as_str())
            .collect();
        assert_eq!(names, vec!["one", "two"]);
        let table: FunctionTable = collect(source).unwrap();
        let one: &FunctionSignature = table.signature(&FunctionName::new("one")).unwrap();
        assert_eq!(one.parameters(), &[]);
        assert_eq!(one.return_type_id(), TypeId::BOOL);
        let two: &FunctionSignature = table.signature(&FunctionName::new("two")).unwrap();
        let parameter_types: Vec<TypeId> = two
            .parameters()
            .iter()
            .map(|parameter: &ParameterDefinition| parameter.type_id())
            .collect();
        assert_eq!(parameter_types, vec![TypeId::BOOL, TypeId::I32]);
        assert_ne!(two.return_type_id(), TypeId::UNIT);
        assert!(table.signature(&FunctionName::new("three")).is_none());
        assert!(collect("").unwrap().signature(&FunctionName::new("one")).is_none());
    }

    #[test]
    fn test_unit_signature() {
        let table: FunctionTable = collect("(function nothing ((ignored ())) () ())").unwrap();
        let signature: &FunctionSignature = table.signature(&FunctionName::new("nothing")).unwrap();
        assert_eq!(signature.return_type_id(), TypeId::UNIT);
        assert_eq!(signature.parameters()[0].type_id(), TypeId::UNIT);
    }

    #[test]
    fn test_unknown_types_in_signatures() {
        let unknown: CheckErrorKind = CheckErrorKind::UnknownType(SmolStr::new("Missing"));
        assert_eq!(error_kind("(function f ((x Missing)) Bool true)"), unknown);
        assert_eq!(error_kind("(function f () Missing true)"), unknown);
    }

    #[test]
    fn test_duplicate_function() {
        assert_eq!(
            error_kind("(function f () Bool true) (function f () Bool false)"),
            CheckErrorKind::DuplicateFunction(FunctionName::new("f"))
        );
    }

    #[test]
    fn test_builtin_names_are_reserved() {
        assert_eq!(
            error_kind("(function + () Bool true)"),
            CheckErrorKind::BuiltinRedefinition(FunctionName::new("+"))
        );
    }

    #[test]
    fn test_duplicate_parameter() {
        assert_eq!(
            error_kind("(function f ((x Bool) (x Bool)) Bool x)"),
            CheckErrorKind::DuplicateParameter {
                function_name: FunctionName::new("f"),
                parameter_name: "x".into(),
            }
        );
    }
}

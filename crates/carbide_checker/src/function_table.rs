use crate::error::{CheckError, CheckErrorKind};
use crate::type_lookup::TypeLookup;
use carbide_ast::{Builtin, FunctionName, HostFunctionDefinition, ParameterDefinition, VariableName};
use carbide_parser::{
    Definition, FunctionDeclaration, HostFunctionDeclaration, Parameter, Span, Spanned, SyntaxTree, TypeReference,
};
use carbide_types::TypeId;
use std::collections::{HashMap, HashSet};

/// Who provides the body of a function.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Implementation {
    /// The program defines the function.
    Program,
    /// The embedding host provides the function.
    Host,
}

/// What a caller of a function needs to know about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FunctionSignature {
    implementation: Implementation,
    parameters: Vec<ParameterDefinition>,
    return_type_id: TypeId,
}

impl FunctionSignature {
    pub(crate) const fn implementation(&self) -> Implementation {
        self.implementation
    }

    pub(crate) fn parameters(&self) -> &[ParameterDefinition] {
        &self.parameters
    }

    pub(crate) const fn return_type_id(&self) -> TypeId {
        self.return_type_id
    }
}

/// What the declaration of a function states, whoever implements it.
struct Declared<'tree> {
    name: &'tree Spanned<FunctionName>,
    parameters: &'tree [Parameter],
    return_type: &'tree Spanned<TypeReference>,
}

impl<'tree> From<&'tree FunctionDeclaration> for Declared<'tree> {
    fn from(declaration: &'tree FunctionDeclaration) -> Self {
        Self {
            name: declaration.name(),
            parameters: declaration.parameters(),
            return_type: declaration.return_type(),
        }
    }
}

impl<'tree> From<&'tree HostFunctionDeclaration> for Declared<'tree> {
    fn from(declaration: &'tree HostFunctionDeclaration) -> Self {
        Self {
            name: declaration.name(),
            parameters: declaration.parameters(),
            return_type: declaration.return_type(),
        }
    }
}

/// The signatures of all functions of a program, so that functions may call each other regardless of order.
pub(crate) struct FunctionTable {
    signatures: HashMap<FunctionName, FunctionSignature>,
    host_definitions: Vec<HostFunctionDefinition>,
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

    /// Collects the signature of every function and host function of `tree`, whose types must be registered already.
    /// Functions and host functions share one namespace.
    pub(crate) fn collect(tree: &SyntaxTree, lookup: TypeLookup<'_>) -> Result<Self, CheckError> {
        let mut table: Self = Self {
            signatures: HashMap::new(),
            host_definitions: Vec::new(),
        };
        for definition in tree.definitions() {
            match definition.item() {
                Definition::Function(declaration) => {
                    table.add(&Declared::from(declaration), Implementation::Program, lookup)?;
                }
                Definition::HostFunction(declaration) => {
                    table.add(&Declared::from(declaration), Implementation::Host, lookup)?;
                }
                _ => {}
            }
        }
        Ok(table)
    }

    /// Adds a function, which must not be a built-in function or be defined already.
    fn add(
        &mut self,
        declared: &Declared<'_>,
        implementation: Implementation,
        lookup: TypeLookup<'_>,
    ) -> Result<(), CheckError> {
        let name: &FunctionName = declared.name.item();
        if Builtin::from_name(name).is_some() {
            let kind: CheckErrorKind = CheckErrorKind::BuiltinRedefinition(name.clone());
            return Err(CheckError::new(kind, declared.name.span()));
        }
        let signature: FunctionSignature = Self::signature_of(declared, implementation, lookup)?;
        if implementation == Implementation::Host {
            self.host_definitions.push(HostFunctionDefinition::new(
                name.clone(),
                signature.parameters().to_vec(),
                signature.return_type_id(),
            ));
        }
        if self.signatures.insert(name.clone(), signature).is_some() {
            let kind: CheckErrorKind = CheckErrorKind::DuplicateFunction(name.clone());
            return Err(CheckError::new(kind, declared.name.span()));
        }
        Ok(())
    }

    /// The host functions of the program, in source order, with their checked signatures.
    pub(crate) fn host_definitions(&self) -> &[HostFunctionDefinition] {
        &self.host_definitions
    }

    pub(crate) fn signature(&self, name: &FunctionName) -> Option<&FunctionSignature> {
        self.signatures.get(name)
    }

    fn signature_of(
        declared: &Declared<'_>,
        implementation: Implementation,
        lookup: TypeLookup<'_>,
    ) -> Result<FunctionSignature, CheckError> {
        let mut parameters: Vec<ParameterDefinition> = Vec::new();
        let mut seen: HashSet<&VariableName> = HashSet::new();
        for parameter in declared.parameters {
            if !seen.insert(parameter.name().item()) {
                let kind: CheckErrorKind = CheckErrorKind::DuplicateParameter {
                    function_name: declared.name.item().clone(),
                    parameter_name: parameter.name().item().clone(),
                };
                return Err(CheckError::new(kind, parameter.name().span()));
            }
            let type_id: TypeId = lookup.resolve(parameter.declared_type())?;
            Self::require_host_type(
                declared,
                implementation,
                (type_id, parameter.declared_type().span()),
                lookup,
            )?;
            parameters.push(ParameterDefinition::new(parameter.name().item().clone(), type_id));
        }
        let return_type_id: TypeId = lookup.resolve(declared.return_type)?;
        Self::require_host_type(
            declared,
            implementation,
            (return_type_id, declared.return_type.span()),
            lookup,
        )?;
        Ok(FunctionSignature {
            implementation,
            parameters,
            return_type_id,
        })
    }

    /// A host function can only use types whose values the VM can check, at the place `used` (a type and where it is
    /// written).
    fn require_host_type(
        declared: &Declared<'_>,
        implementation: Implementation,
        used: (TypeId, Span),
        lookup: TypeLookup<'_>,
    ) -> Result<(), CheckError> {
        let (type_id, span): (TypeId, Span) = used;
        if implementation == Implementation::Program || lookup.is_host_type(type_id) {
            return Ok(());
        }
        let kind: CheckErrorKind = CheckErrorKind::UnsupportedHostType {
            function_name: declared.name.item().clone(),
            type_name: lookup.name_of(type_id),
        };
        Err(CheckError::new(kind, span))
    }
}

#[cfg(test)]
mod tests {
    use super::{FunctionSignature, FunctionTable, Implementation};
    use crate::error::{CheckError, CheckErrorKind};
    use crate::test_support::TypeFixture;
    use carbide_ast::{FunctionName, HostFunctionDefinition, ParameterDefinition};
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
    fn test_host_functions_share_the_namespace_of_functions() {
        let table: FunctionTable = collect(
            "(function-host now () Float64) (function-host scale ((a Float64) (b Int32)) Bool) (function f () Bool true)",
        )
        .unwrap();
        let now: &FunctionSignature = table.signature(&FunctionName::new("now")).unwrap();
        assert_eq!(now.implementation(), Implementation::Host);
        assert_eq!(now.parameters(), &[]);
        assert_eq!(now.return_type_id(), TypeId::F64);
        let scale: &FunctionSignature = table.signature(&FunctionName::new("scale")).unwrap();
        assert_eq!(scale.parameters().len(), 2);
        let program: &FunctionSignature = table.signature(&FunctionName::new("f")).unwrap();
        assert_eq!(program.implementation(), Implementation::Program);
        let tree: SyntaxTree = SyntaxTree::parse("(function f () Bool true) (function-host a () Bool)").unwrap();
        assert_eq!(FunctionTable::declarations(&tree).count(), 1);
    }

    #[test]
    fn test_host_definitions_keep_the_order_of_the_source() {
        let none: FunctionTable = collect("(function f () Bool true)").unwrap();
        assert!(none.host_definitions().is_empty());
        let one: FunctionTable = collect("(function-host a ((x Bool)) Float64)").unwrap();
        assert_eq!(one.host_definitions().len(), 1);
        assert_eq!(one.host_definitions()[0].return_type_id(), TypeId::F64);
        let many: FunctionTable =
            collect("(function-host b () Bool) (function f () Bool true) (function-host a () Bool)").unwrap();
        let names: Vec<&str> = many
            .host_definitions()
            .iter()
            .map(|definition: &HostFunctionDefinition| definition.name().as_str())
            .collect();
        assert_eq!(names, vec!["b", "a"]);
    }

    #[test]
    fn test_host_function_errors() {
        let duplicate: CheckErrorKind = CheckErrorKind::DuplicateFunction(FunctionName::new("f"));
        assert_eq!(
            error_kind("(function-host f () Bool) (function-host f () Bool)"),
            duplicate
        );
        assert_eq!(
            error_kind("(function f () Bool true) (function-host f () Bool)"),
            duplicate
        );
        assert_eq!(
            error_kind("(function-host f () Bool) (function f () Bool true)"),
            duplicate
        );
        assert_eq!(
            error_kind("(function-host + () Bool)"),
            CheckErrorKind::BuiltinRedefinition(FunctionName::new("+"))
        );
        assert_eq!(
            error_kind("(function-host f ((x Bool) (x Bool)) Bool)"),
            CheckErrorKind::DuplicateParameter {
                function_name: FunctionName::new("f"),
                parameter_name: "x".into(),
            }
        );
        assert_eq!(
            error_kind("(function-host f ((x Missing)) Bool)"),
            CheckErrorKind::UnknownType(SmolStr::new("Missing"))
        );
        assert_eq!(
            error_kind("(function-host f () Missing)"),
            CheckErrorKind::UnknownType(SmolStr::new("Missing"))
        );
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

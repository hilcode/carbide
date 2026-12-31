use crate::error::{CheckError, CheckErrorKind};
use crate::lookup::TypeLookup;
use carbide_ast::{FunctionSignature, FunctionSignatureBuilder, VacantParameter};
use carbide_parser::{FunctionDeclaration, Parameter, Spanned};
use carbide_types::{Builtin, FunctionName, SpecialForm};
use std::collections::HashMap;

/// The signatures of the functions that have been checked, which are the ones that can be called.
#[derive(Default)]
pub(crate) struct SignatureTable {
    by_name: HashMap<FunctionName, FunctionSignature>,
}

impl SignatureTable {
    pub(crate) fn insert(&mut self, name: FunctionName, signature: FunctionSignature) {
        self.by_name.insert(name, signature);
    }

    pub(crate) fn get(&self, name: &FunctionName) -> Option<&FunctionSignature> {
        self.by_name.get(name)
    }

    /// Whether the language itself defines `name`.
    fn is_builtin(name: &FunctionName) -> bool {
        Builtin::from_name(name).is_some() || SpecialForm::from_name(name).is_some()
    }

    /// The signature of a function that is about to be checked. Its name must be free, and its types registered.
    pub(crate) fn signature_of(
        &self,
        declaration: &FunctionDeclaration,
        lookup: TypeLookup<'_>,
    ) -> Result<FunctionSignature, CheckError> {
        let name: &Spanned<FunctionName> = declaration.name();
        if Self::is_builtin(name.item()) {
            return Err(CheckErrorKind::BuiltinRedefinition(name.item().clone()).at(name.span()));
        }
        if self.by_name.contains_key(name.item()) {
            return Err(CheckErrorKind::DuplicateFunction(name.item().clone()).at(name.span()));
        }
        let mut builder: FunctionSignatureBuilder = FunctionSignatureBuilder::new();
        for parameter in declaration.parameters() {
            let parameter: &Parameter = parameter.item();
            let Some(vacant_parameter): Option<VacantParameter<'_>> =
                builder.vacant_parameter(parameter.name().item().clone())
            else {
                let kind: CheckErrorKind = CheckErrorKind::DuplicateParameter {
                    function_name: declaration.name().item().clone(),
                    parameter_name: parameter.name().item().clone(),
                };
                return Err(kind.at(parameter.name().span()));
            };
            vacant_parameter.declare(lookup.resolve(parameter.declared_type())?);
        }
        Ok(builder.finish(lookup.resolve(declaration.return_type())?))
    }
}

#[cfg(test)]
mod tests {
    use crate::checker::Checker;

    #[test]
    fn test_functions_can_call_the_ones_before_them() {
        Checker::accept(
            "(function bottom () Int32 1i32) (function left () Int32 (bottom))
             (function right () Int32 (bottom)) (function top () Int32 (+ (left) (right)))",
        );
    }

    #[test]
    fn test_functions_cannot_be_called_before_they_are_defined() {
        assert_eq!(
            Checker::reject("(function f () Int32 (g)) (function g () Int32 (f))"),
            "1:23: Function `g` is not defined at this point"
        );
    }

    #[test]
    fn test_a_function_cannot_call_itself() {
        assert_eq!(
            Checker::reject("(function f () Int32 (f))"),
            "1:23: Function `f` calls itself, but recursion is not supported"
        );
    }

    #[test]
    fn test_long_chain_of_calls() {
        const LENGTH: usize = 100_000;
        let mut source: String = String::from("(function f0 () Int32 1i32)");
        for index in 1..LENGTH {
            source.push_str(&format!("(function f{index} () Int32 (f{}))", index - 1));
        }
        Checker::accept(&source);
    }

    #[test]
    fn test_invalid_signatures_are_rejected() {
        let cases: [(&str, &str); 4] = [
            (
                "(function f () Int32 1i32) (function f () Int32 2i32)",
                "1:38: Function `f` is already defined",
            ),
            (
                "(function sqrt () Int32 1i32)",
                "1:11: `sqrt` is a built-in function and cannot be defined again",
            ),
            (
                "(function == () Int32 1i32)",
                "1:11: `==` is a built-in function and cannot be defined again",
            ),
            (
                "(function f ((a Int32) (a Bool)) Int32 1i32)",
                "1:25: Function `f` has the parameter `a` more than once",
            ),
        ];
        for (source, message) in cases {
            assert_eq!(Checker::reject(source), message);
        }
    }
}

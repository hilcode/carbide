use crate::error::CliError;
use carbide_ast::{FunctionDefinition, Module};
use carbide_checker::Checker;
use carbide_compiler::Compiler;
use carbide_parser::SyntaxTree;
use carbide_types::TypeId;
use carbide_vm::{CarbideVm, Program, Value, ValuePrinter};

/// The standalone language environment: programs run without an embedding host or a genetic programming run.
pub struct Standalone;

impl Standalone {
    const ENTRY_FUNCTION: &'static str = "main";

    /// Parses and type-checks `source`.
    pub fn check(source: &str) -> Result<Module, CliError> {
        let tree: SyntaxTree = SyntaxTree::parse(source)?;
        Ok(Checker::check(&tree)?)
    }

    /// Checks, compiles, and runs `source`, and returns the result of `main` in Carbide syntax.
    pub fn run(source: &str) -> Result<String, CliError> {
        let module: Module = Self::check(source)?;
        let program: Program = Compiler::compile(&module, Self::ENTRY_FUNCTION)?;
        let result: Value = CarbideVm::new().execute(&program)?;
        let return_type_id: TypeId = module
            .find_function(Self::ENTRY_FUNCTION)
            .map(FunctionDefinition::return_type_id)
            .expect("the compiler found the entry function");
        Ok(ValuePrinter::print(module.registry(), return_type_id, &result)?)
    }
}

#[cfg(test)]
mod tests {
    use super::Standalone;
    use crate::error::CliError;
    use carbide_types::TypeId;
    use carbide_vm::PrintError;

    #[test]
    fn test_run_prints_the_result() {
        assert_eq!(
            Standalone::run("(function main () Int32 (+ 1i32 2i32))").unwrap(),
            "3i32"
        );
    }

    #[test]
    fn test_each_class_of_error() {
        assert!(matches!(Standalone::run("(function"), Err(CliError::Parse(_))));
        assert!(matches!(
            Standalone::run("(function main () Int32 true)"),
            Err(CliError::Check(_))
        ));
        assert!(matches!(
            Standalone::run("(function other () Int32 1i32)"),
            Err(CliError::Compile(_))
        ));
        assert!(matches!(
            Standalone::run("(function main () Int32 (/ 1i32 0i32))"),
            Err(CliError::Runtime(_))
        ));
    }

    #[test]
    fn test_print_failure_is_a_print_error() {
        assert!(matches!(
            CliError::from(PrintError::UnknownType(TypeId::I32)),
            CliError::Print(_)
        ));
    }

    #[test]
    fn test_check_does_not_need_main() {
        assert!(Standalone::check("(function other () Int32 1i32)").is_ok());
    }
}

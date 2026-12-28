use crate::diagnostic::Diagnostic;
use carbide_checker::{Checker, Module};
use carbide_compiler::Compiler;
use carbide_parser::DefinitionTree;
use carbide_types::{FunctionName, Span, TypeId};
use carbide_vm::{CarbideVm, ExecutionError, Program, Value, ValuePrinter};
use std::io::{Result as IoResult, Write};

/// The standalone language environment: programs run without an embedding host or a genetic programming run.
pub(crate) struct Standalone;

/// What `main` returned, with what it takes to write it.
pub(crate) struct MainResult {
    module: Module,
    return_type_id: TypeId,
    value: Value,
}

impl MainResult {
    /// Writes the result to `output` in Carbide syntax.
    pub(crate) fn print(&self, output: &mut dyn Write) -> IoResult<()> {
        ValuePrinter::print(
            |type_id: TypeId| self.module.type_kind(type_id),
            self.return_type_id,
            &self.value,
            output,
        )
    }
}

impl Standalone {
    const ENTRY_NAME: &'static str = "main";

    /// Parses and type-checks `source`.
    pub(crate) fn check(source: &str) -> Result<Module, Diagnostic> {
        let tree: DefinitionTree = DefinitionTree::parse(source)?;
        Ok(Checker::check(&tree)?)
    }

    /// Checks, compiles, and runs `source`.
    pub(crate) fn run(source: &str) -> Result<MainResult, Diagnostic> {
        let module: Module = Self::check(source)?;
        let entry_name: FunctionName = FunctionName::new(Self::ENTRY_NAME).expect("`main` is a function name");
        let program: Program = Compiler::compile(&module, &entry_name)?;
        let value: Value = CarbideVm::new()
            .execute(&program)
            .map_err(|error: ExecutionError| Self::runtime_diagnostic(&module, &error))?;
        let return_type_id: TypeId = module
            .function(&entry_name)
            .expect("the compiler found the entry function")
            .signature()
            .return_type_id();
        Ok(MainResult {
            module,
            return_type_id,
            value,
        })
    }

    fn runtime_diagnostic(module: &Module, error: &ExecutionError) -> Diagnostic {
        let span: Option<Span> = module.source_map().span_of(error.location());
        Diagnostic::new(format!("runtime error: {error}"), span)
    }
}

#[cfg(test)]
mod tests {
    use super::Standalone;
    use crate::diagnostic::Diagnostic;
    use std::path::Path;

    impl Standalone {
        /// The result of running `source`, or the first line of its diagnostic.
        fn outcome(source: &str) -> Result<String, String> {
            match Self::run(source) {
                Ok(result) => {
                    let mut printed: Vec<u8> = Vec::new();
                    result.print(&mut printed).unwrap();
                    Ok(String::from_utf8(printed).unwrap())
                }
                Err(diagnostic) => {
                    let rendered: String = diagnostic.render(Path::new("a.cb"), source);
                    Err(rendered.lines().next().unwrap().to_owned())
                }
            }
        }
    }

    #[test]
    fn test_the_result_of_main_is_printed() {
        assert_eq!(
            Standalone::outcome("(function main () Int32 (+ 1i32 2i32))"),
            Ok("3i32".to_owned())
        );
    }

    #[test]
    fn test_each_class_of_error() {
        assert_eq!(
            Standalone::outcome("(function"),
            Err("a.cb:1:1: error: This `(` is never closed".to_owned())
        );
        assert_eq!(
            Standalone::outcome("(function main () Int32 true)"),
            Err("a.cb:1:25: error: Expected type `Int32`, found `Bool`".to_owned())
        );
        assert_eq!(
            Standalone::outcome(""),
            Err("a.cb: error: The program has no function `main` to run".to_owned())
        );
        assert_eq!(
            Standalone::outcome("(function main () Int32 (/ 1i32 0i32))"),
            Err("a.cb:1:25: error: runtime error: Division by zero in function `main`".to_owned())
        );
    }

    #[test]
    fn test_checking_needs_no_main_function() {
        let checked: Result<(), Diagnostic> = Standalone::check("").map(|_| ());
        assert_eq!(checked, Ok(()));
    }
}

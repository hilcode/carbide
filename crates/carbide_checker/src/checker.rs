use crate::body::BodyChecker;
use crate::error::CheckError;
use crate::lookup::TypeLookup;
use crate::module::Module;
use crate::signature::SignatureTable;
use crate::type_registrar::TypeRegistrar;
use carbide_ast::{FunctionDefinition, FunctionSignature};
use carbide_parser::{Definition, DefinitionTree, Spanned};
use carbide_types::{SourceMap, Span, TypeId, TypeRegistry};

/// Turns a syntax tree into a typed `Module`, or reports the first thing that is wrong with it.
pub struct Checker;

impl Checker {
    /// Resolves the names of `tree` and checks its types. A definition can only use the definitions before it.
    /// The type definitions and functions of the module keep the order of the source.
    ///
    /// # Errors
    ///
    /// If the program is not valid.
    pub fn check(tree: &DefinitionTree) -> Result<Module, CheckError> {
        let registry: TypeRegistry = TypeRegistry::new();
        let lookup: TypeLookup<'_> = TypeLookup::new(&registry);
        let registrar: TypeRegistrar<'_> = TypeRegistrar::new(&registry);
        let mut signature_table: SignatureTable = SignatureTable::default();
        let mut defined_type_ids: Vec<TypeId> = Vec::new();
        let mut functions: Vec<FunctionDefinition> = Vec::new();
        let mut source_map: SourceMap = SourceMap::default();
        for definition in tree.definitions().iter().map(Spanned::item) {
            match definition {
                Definition::NewType(declaration) => defined_type_ids.push(registrar.register_new_type(declaration)?),
                Definition::Struct(declaration) => defined_type_ids.push(registrar.register_struct(declaration)?),
                Definition::Enum(declaration) => defined_type_ids.push(registrar.register_enum(declaration)?),
                Definition::Function(declaration) => {
                    let signature: FunctionSignature = signature_table.signature_of(declaration, lookup)?;
                    // The body is checked before the signature is added, so a function cannot call itself.
                    let (function, node_spans): (FunctionDefinition, Vec<Span>) =
                        BodyChecker::check_function(declaration, &signature, lookup, &signature_table)?;
                    source_map.add_function(function.name().clone(), node_spans);
                    functions.push(function);
                    signature_table.insert(declaration.name().item().clone(), signature);
                }
            }
        }
        Ok(Module::new(registry, defined_type_ids, functions, source_map))
    }
}

/// Helpers for the tests of this crate, which write programs as source text.
#[cfg(test)]
pub(crate) mod test_support {
    use super::Checker;
    use crate::error::CheckError;
    use crate::module::Module;
    use carbide_parser::DefinitionTree;

    impl Checker {
        fn check_source(source: &str) -> Result<Module, CheckError> {
            Self::check(&DefinitionTree::parse(source).unwrap())
        }

        /// The module of a program that is valid.
        pub(crate) fn accept(source: &str) -> Module {
            Self::check_source(source).expect(source)
        }

        /// The message of the error of a program that is not valid.
        pub(crate) fn reject(source: &str) -> String {
            Self::check_source(source).err().expect(source).to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Checker;
    use crate::module::Module;
    use carbide_ast::{FunctionDefinition, NodeRef, ParameterDefinition};
    use carbide_types::{NodeLocation, Span, TypeId, TypeName};

    #[test]
    fn test_the_source_map_has_the_span_of_every_node() {
        let source: &str = "(struct P (x Int32)) (function f ((a Int32)) Int32 \
                            (let ((p (P a)) (b 1i32)) (match (if true p.x (+ b a)) (found found))))";
        let module: Module = Checker::accept(source);
        let function: &FunctionDefinition = &module.functions()[0];
        let written: Vec<&str> = function
            .body()
            .node_refs()
            .map(|node: NodeRef<'_>| {
                let location: NodeLocation = NodeLocation::new(function.name().clone(), node.position());
                let span: Span = module.source_map().span_of(&location).unwrap();
                &source[span.start().column() as usize - 1..span.end().column() as usize - 1]
            })
            .collect();
        // Children come before their parents, and each node of a `let` with two bindings has the span of the whole.
        let whole_let: &str = "(let ((p (P a)) (b 1i32)) (match (if true p.x (+ b a)) (found found)))";
        assert_eq!(
            written,
            [
                "a",
                "(P a)",
                "1i32",
                "true",
                "p",
                "p.x",
                "b",
                "a",
                "(+ b a)",
                "(if true p.x (+ b a))",
                "found",
                "(match (if true p.x (+ b a)) (found found))",
                whole_let,
                whole_let,
            ]
        );
    }

    #[test]
    fn test_empty_program() {
        let module: Module = Checker::accept("");
        assert!(module.defined_type_ids().is_empty());
        assert!(module.functions().is_empty());
    }

    #[test]
    fn test_single_definition() {
        let module: Module = Checker::accept("(struct Empty)");
        assert_eq!(module.defined_type_ids().len(), 1);
        assert!(module.functions().is_empty());

        let module: Module = Checker::accept("(function one () Int32 1i32)");
        assert!(module.defined_type_ids().is_empty());
        assert_eq!(module.functions().len(), 1);
    }

    #[test]
    fn test_many_definitions_keep_their_order() {
        let module: Module = Checker::accept(
            "(new-type Id Word64) (struct User (id Id)) (enum Role (Admin) (Guest String))
             (function second ((user User)) Id user.id)
             (function another ((user User)) Id (second user))",
        );
        let type_names: Vec<TypeName> = module
            .defined_type_ids()
            .iter()
            .map(|&type_id: &TypeId| module.type_kind(type_id).name().expect("a defined type has a name"))
            .collect();
        assert_eq!(
            type_names,
            ["Id", "User", "Role"].map(|name: &str| TypeName::new(name).unwrap())
        );
        let function_names: Vec<String> = module
            .functions()
            .iter()
            .map(|function: &FunctionDefinition| function.name().to_string())
            .collect();
        assert_eq!(function_names, ["second", "another"]);
        let second: &FunctionDefinition = &module.functions()[0];
        let user_type_id: TypeId = module.defined_type_ids()[1];
        let parameter_types: Vec<TypeId> = second
            .signature()
            .parameters()
            .iter()
            .map(ParameterDefinition::type_id)
            .collect();
        assert_eq!(parameter_types, [user_type_id]);
        assert_eq!(second.signature().return_type_id(), module.defined_type_ids()[0]);
    }

    #[test]
    fn test_every_node_carries_its_type() {
        let module: Module = Checker::accept(
            "(struct Point (x Float64) (y Float64))
             (function f ((p Point)) Bool (let ((sum (+ p.x p.y))) (if (< sum 0.0f64) true false)))",
        );
        let point: TypeId = module.defined_type_ids()[0];
        let type_ids: Vec<TypeId> = module.functions()[0].body().node_refs().map(NodeRef::type_id).collect();
        let (float, boolean): (TypeId, TypeId) = (TypeId::F64, TypeId::BOOL);
        // p, p.x, p, p.y, +, sum, 0.0, <, true, false, if, let
        let expected: [TypeId; 12] = [
            point, float, point, float, float, float, float, boolean, boolean, boolean, boolean, boolean,
        ];
        assert_eq!(type_ids, expected);
    }

    #[test]
    fn test_constructions_calls_and_matches_carry_their_types() {
        let module: Module = Checker::accept(
            "(new-type Id Int32) (struct User (id Id))
             (function make ((id Id)) User (User id))
             (function f () Bool (match (make (Id 1i32)) ((User x) true)))",
        );
        let (id, user): (TypeId, TypeId) = (module.defined_type_ids()[0], module.defined_type_ids()[1]);
        let type_ids: Vec<Vec<TypeId>> = module
            .functions()
            .iter()
            .map(|function: &FunctionDefinition| function.body().node_refs().map(NodeRef::type_id).collect())
            .collect();
        // id, User
        assert_eq!(type_ids[0], [id, user]);
        // 1, Id, make, true, match
        assert_eq!(type_ids[1], [TypeId::I32, id, user, TypeId::BOOL, TypeId::BOOL]);
    }
}

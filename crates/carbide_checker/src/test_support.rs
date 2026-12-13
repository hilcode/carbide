//! Helpers shared by the tests of the checker.

use crate::checker::Checker;
use crate::error::{CheckError, CheckErrorKind};
use crate::function_table::FunctionTable;
use crate::type_declarations::TypeDeclarations;
use crate::type_lookup::TypeLookup;
use carbide_ast::{
    Builtin, Callee, FunctionDefinition, MatchPattern, Module, NodeKind, NodeRef, ParameterDefinition,
    PatternConstructor, VariableName,
};
use carbide_parser::{
    ConstructorName, ExpressionKind, FunctionDeclaration, NestingLimit, Pattern, Spanned, SyntaxTree, TypeReference,
};
use carbide_types::{FieldDef, TypeId, TypeKind, TypeRegistry, VariantIndex};
use std::collections::HashMap;
use std::sync::Arc;

/// Parses with room for the checker's own depth limit to be the one that is reached.
pub(crate) fn parse(source: &str) -> SyntaxTree {
    SyntaxTree::parse_with_limit(source, NestingLimit::new(512)).unwrap()
}

pub(crate) fn check_source(source: &str) -> Result<Module, CheckError> {
    Checker::check(&parse(source))
}

/// Checks a program that is expected to be valid, and verifies the types of every node of the result.
pub(crate) fn module(source: &str) -> Module {
    let module: Module = check_source(source).unwrap();
    assert_well_typed(&module);
    module
}

pub(crate) fn error_kind(source: &str) -> CheckErrorKind {
    check_source(source).unwrap_err().kind().clone()
}

/// A program of one function whose body is `body`, with a few types defined.
pub(crate) fn body_source(body: &str) -> String {
    format!(
        "(struct Point (x Float64) (y Float64)) (struct Line (start Point) (end Point)) (struct Empty) \
         (new-type Meters Float64) (new-type Distance Meters) \
         (enum Shape (Circle Float64) (Rectangle Float64 Float64) (Dot)) \
         (function main ((flag Bool) (count Int32) (point Point) (shape Shape)) Float64 {body})"
    )
}

pub(crate) fn module_with_body(body: &str) -> Module {
    module(&body_source(body))
}

pub(crate) fn body_error(body: &str) -> CheckErrorKind {
    error_kind(&body_source(body))
}

fn function_body(text: &str) -> ExpressionKind {
    let tree: SyntaxTree = parse(&format!("(function f () () {text})"));
    let declaration: &FunctionDeclaration = FunctionTable::declarations(&tree).next().expect("a function");
    declaration.body().item().clone()
}

pub(crate) fn constructor(text: &str) -> ConstructorName {
    match function_body(text) {
        ExpressionKind::Construct { constructor, .. } => constructor.item().clone(),
        other => panic!("not a constructor: {other:?}"),
    }
}

pub(crate) fn pattern(text: &str) -> Pattern {
    match function_body(&format!("(match x ({text} 0i32))")) {
        ExpressionKind::Match { arms, .. } => arms[0].pattern().clone(),
        other => panic!("not a match: {other:?}"),
    }
}

pub(crate) fn type_reference(text: &str) -> Spanned<TypeReference> {
    let tree: SyntaxTree = parse(&format!("(function f ((parameter {text})) () ())"));
    let declaration: &FunctionDeclaration = FunctionTable::declarations(&tree).next().expect("a function");
    declaration.parameters()[0].declared_type().clone()
}

/// A registry with the types that a program defines.
pub(crate) struct TypeFixture {
    registry: TypeRegistry,
}

impl TypeFixture {
    pub(crate) fn new(type_definitions: &str) -> Self {
        let registry: TypeRegistry = TypeRegistry::new();
        TypeDeclarations::register(&parse(type_definitions), &registry).unwrap();
        Self { registry }
    }

    pub(crate) fn variant_index(&self, enum_name: &str, variant_name: &str) -> VariantIndex {
        variant_index(&self.registry, enum_name, variant_name)
    }

    pub(crate) fn lookup(&self) -> TypeLookup<'_> {
        TypeLookup::new(&self.registry)
    }

    pub(crate) fn type_id(&self, name: &str) -> TypeId {
        self.registry.find_type_id(name).unwrap()
    }
}

/// The index of the variant `variant_name` of the enum `enum_name`.
pub(crate) fn variant_index(registry: &TypeRegistry, enum_name: &str, variant_name: &str) -> VariantIndex {
    let kind: Arc<TypeKind> = registry.get_kind(registry.find_type_id(enum_name).unwrap()).unwrap();
    let TypeKind::Enum(definition) = &*kind else {
        panic!("{enum_name} is not an enum");
    };
    definition.variant_index(&variant_name.into()).unwrap()
}

/// Re-derives the type of every node from the types of its children, as the rules of the language give it, and
/// asserts that the checker stored the same. Also asserts that no node of a body is unreachable.
pub(crate) fn assert_well_typed(module: &Module) {
    for function in module.functions() {
        let mut verifier: Verifier = Verifier { module, visited: 0 };
        let scope: HashMap<VariableName, TypeId> = function
            .parameters()
            .iter()
            .map(|parameter: &ParameterDefinition| (parameter.name().clone(), parameter.type_id()))
            .collect();
        let root_type_id: TypeId = verifier.visit(function.body().root(), &scope);
        assert_eq!(root_type_id, function.return_type_id(), "{}", function.name());
        assert_eq!(
            verifier.visited,
            function.body().node_refs().len(),
            "{}",
            function.name()
        );
    }
}

struct Verifier<'module> {
    module: &'module Module,
    visited: usize,
}

impl Verifier<'_> {
    /// The types of the values that `constructor` holds.
    fn part_type_ids(&self, constructor: PatternConstructor) -> Vec<TypeId> {
        match (
            constructor,
            &*self.module.registry().get_kind(constructor.type_id()).unwrap(),
        ) {
            (PatternConstructor::Struct { .. }, TypeKind::Struct(definition)) => {
                definition.fields().iter().map(FieldDef::type_id).collect()
            }
            (PatternConstructor::NewType { .. }, TypeKind::NewType(definition)) => vec![definition.wrapped_type_id()],
            (PatternConstructor::Variant { variant_index, .. }, TypeKind::Enum(definition)) => {
                definition.variant(variant_index).unwrap().payload_types().to_vec()
            }
            (constructor, kind) => panic!("{constructor:?} does not construct {kind:?}"),
        }
    }

    /// Verifies a subtree, and returns the type of its root.
    fn visit(&mut self, node: NodeRef<'_>, scope: &HashMap<VariableName, TypeId>) -> TypeId {
        self.visited += 1;
        let type_id: TypeId = node.type_id();
        let children: Vec<NodeRef<'_>> = node.children().collect();
        match node.kind().clone() {
            NodeKind::Literal(literal) => {
                assert!(children.is_empty());
                assert_eq!(literal.type_id(), type_id);
            }
            NodeKind::Variable(name) => {
                assert!(children.is_empty());
                assert_eq!(scope[&name], type_id, "{name}");
            }
            NodeKind::LocalLet { variable_name } => {
                let value_type_id: TypeId = self.visit(children[0], scope);
                let mut inner: HashMap<VariableName, TypeId> = scope.clone();
                assert!(inner.insert(variable_name, value_type_id).is_none());
                assert_eq!(self.visit(children[1], &inner), type_id);
                assert_eq!(children.len(), 2);
            }
            NodeKind::IfBranch => {
                assert_eq!(self.visit(children[0], scope), TypeId::BOOL);
                assert_eq!(self.visit(children[1], scope), type_id);
                assert_eq!(self.visit(children[2], scope), type_id);
                assert_eq!(children.len(), 3);
            }
            NodeKind::Call {
                callee: Callee::Function(function_name),
            } => {
                let callee: &FunctionDefinition = self.module.find_function(function_name.as_str()).unwrap();
                let argument_type_ids: Vec<TypeId> = self.visit_all(&children, scope);
                let parameter_type_ids: Vec<TypeId> =
                    callee.parameters().iter().map(ParameterDefinition::type_id).collect();
                assert_eq!(argument_type_ids, parameter_type_ids);
                assert_eq!(callee.return_type_id(), type_id);
            }
            NodeKind::ConstructStruct { struct_type_id } => {
                self.visit_construction(PatternConstructor::Struct { struct_type_id }, &children, type_id, scope);
            }
            NodeKind::ConstructEnum {
                enum_type_id,
                variant_index,
            } => {
                let constructor: PatternConstructor = PatternConstructor::Variant {
                    enum_type_id,
                    variant_index,
                };
                self.visit_construction(constructor, &children, type_id, scope);
            }
            NodeKind::ConstructNewType { new_type_id } => {
                self.visit_construction(PatternConstructor::NewType { new_type_id }, &children, type_id, scope);
            }
            NodeKind::FieldAccess { field_index } => {
                let instance_type_id: TypeId = self.visit(children[0], scope);
                let constructor: PatternConstructor = PatternConstructor::Struct {
                    struct_type_id: instance_type_id,
                };
                assert_eq!(self.part_type_ids(constructor)[usize::from(field_index)], type_id);
                assert_eq!(children.len(), 1);
            }
            NodeKind::Match { patterns } => self.visit_match(&patterns, &children, type_id, scope),
            NodeKind::Call {
                callee: Callee::Builtin(builtin),
            } => {
                let operand_type_ids: Vec<TypeId> = self.visit_all(&children, scope);
                let expected: TypeId = match builtin {
                    Builtin::Add
                    | Builtin::Subtract
                    | Builtin::Multiply
                    | Builtin::Divide
                    | Builtin::Remainder
                    | Builtin::SquareRoot => operand_type_ids[0],
                    _ => TypeId::BOOL,
                };
                assert_eq!(expected, type_id, "{builtin}");
            }
        }
        type_id
    }

    fn visit_construction(
        &mut self,
        constructor: PatternConstructor,
        children: &[NodeRef<'_>],
        type_id: TypeId,
        scope: &HashMap<VariableName, TypeId>,
    ) {
        assert_eq!(self.visit_all(children, scope), self.part_type_ids(constructor));
        assert_eq!(constructor.type_id(), type_id);
    }

    fn visit_all(&mut self, children: &[NodeRef<'_>], scope: &HashMap<VariableName, TypeId>) -> Vec<TypeId> {
        children
            .iter()
            .map(|&child: &NodeRef<'_>| self.visit(child, scope))
            .collect()
    }

    fn visit_match(
        &mut self,
        patterns: &[MatchPattern],
        children: &[NodeRef<'_>],
        type_id: TypeId,
        scope: &HashMap<VariableName, TypeId>,
    ) {
        assert_eq!(children.len(), patterns.len() + 1);
        let scrutinee_type_id: TypeId = self.visit(children[0], scope);
        for (pattern, &body) in patterns.iter().zip(&children[1..]) {
            assert_eq!(pattern.type_id(), scrutinee_type_id);
            let mut inner: HashMap<VariableName, TypeId> = scope.clone();
            self.bind_pattern(pattern, &mut inner);
            assert_eq!(self.visit(body, &inner), type_id);
        }
    }

    fn bind_pattern(&self, pattern: &MatchPattern, scope: &mut HashMap<VariableName, TypeId>) {
        match pattern {
            MatchPattern::Binding { variable_name, type_id } => {
                assert!(scope.insert(variable_name.clone(), *type_id).is_none());
            }
            MatchPattern::Constructor { constructor, fields } => {
                let field_type_ids: Vec<TypeId> = fields.iter().map(MatchPattern::type_id).collect();
                assert_eq!(field_type_ids, self.part_type_ids(*constructor));
                for field in fields {
                    self.bind_pattern(field, scope);
                }
            }
        }
    }
}

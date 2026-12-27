use crate::builtin_signature::BuiltinSignature;
use crate::constructor::Constructor;
use crate::coverage::{CoverageFlaw, MatchCoverage};
use crate::error::{ArgumentRecipient, CheckError, CheckErrorKind};
use crate::lookup::TypeLookup;
use crate::pattern::{CheckedPattern, PatternChecker};
use crate::signature::SignatureTable;
use carbide_ast::{
    AstBuffer, AstBuilder, AstError, Callee, FunctionDefinition, FunctionSignature, MatchPattern, NodeSpec,
    ParameterDefinition, TreeError, VariableName,
};
use carbide_parser::{
    ConstructorName, ExpressionKind, ExpressionNode, FunctionDeclaration, LetBinding, MatchArm, Spanned,
};
use carbide_types::{Arity, Builtin, FieldDef, FieldIndex, FieldName, FunctionName, Span, TypeId, TypeKind};
use std::collections::{HashMap, HashSet};
use std::mem::take;
use std::sync::Arc;

/// An expression with children, some of which are still to be checked.
struct Frame<'tree, 'context> {
    span: Span,
    children: Vec<ExpressionNode<'tree>>,
    /// The types of the children that have been checked, which are the first ones.
    child_type_ids: Vec<TypeId>,
    pending: PendingExpression<'tree, 'context>,
}

impl<'tree> Frame<'tree, '_> {
    fn next_child(&self) -> Option<ExpressionNode<'tree>> {
        self.children.get(self.child_type_ids.len()).copied()
    }
}

/// What a `Frame` has to know about its expression, besides the children.
enum PendingExpression<'tree, 'context> {
    FieldAccess(&'tree Spanned<FieldName>),
    /// A call of a function of the program.
    Call {
        function: &'tree FunctionName,
        signature: &'context FunctionSignature,
    },
    Construct(Constructor),
    Operation(Builtin),
    Let(&'tree [Spanned<LetBinding>]),
    If,
    Match {
        arms: &'tree [Spanned<MatchArm>],
        /// The patterns of the arms so far.
        patterns: Vec<MatchPattern>,
        /// The variables of the arm whose body is being checked.
        bound_names: Vec<VariableName>,
    },
}

/// What checking the outermost part of an expression leads to.
enum Entered<'tree, 'context> {
    /// The expression has no children, and has been checked.
    Leaf(TypeId),
    Branch(Frame<'tree, 'context>),
}

/// Checks the body of one function, building its typed `AstBuffer` as it goes. Every node is added after its
/// children. The expressions whose children are being checked are kept on a stack, so nothing recurses.
pub(crate) struct BodyChecker<'context> {
    lookup: TypeLookup<'context>,
    signature_table: &'context SignatureTable,
    function_name: &'context FunctionName,
    builder: AstBuilder,
    /// Where each node that has been added was written, in the same order.
    node_spans: Vec<Span>,
    scope: HashMap<VariableName, TypeId>,
    /// Names of the `let` bindings before the value being checked. They are not visible yet, but the value ends up
    /// inside their `Let` nodes, so defining one of them again there would nest a second binding of the name
    /// inside the first.
    pending_let_names: HashSet<VariableName>,
}

impl<'context> BodyChecker<'context> {
    /// Checks `declaration`, which has the `signature`, and which can call the functions in `signature_table`.
    pub(crate) fn check_function(
        declaration: &'context FunctionDeclaration,
        signature: &FunctionSignature,
        lookup: TypeLookup<'context>,
        signature_table: &'context SignatureTable,
    ) -> Result<(FunctionDefinition, Vec<Span>), CheckError> {
        let name: &FunctionName = declaration.name().item();
        let root: ExpressionNode<'_> = declaration.body().root();
        let mut checker: Self = Self {
            lookup,
            signature_table,
            function_name: name,
            builder: AstBuilder::with_limit(root.limit()),
            node_spans: Vec::new(),
            scope: signature
                .parameters()
                .iter()
                .map(|parameter: &ParameterDefinition| (parameter.name().clone(), parameter.type_id()))
                .collect(),
            pending_let_names: HashSet::new(),
        };
        let body_type_id: TypeId = checker.check_expression(root)?;
        lookup.expect_type(body_type_id, signature.return_type_id(), root.span())?;
        let body: AstBuffer = Self::finish_body(checker.builder, root.span())?;
        let function: FunctionDefinition = FunctionDefinition::new(name.clone(), signature.clone(), body);
        Ok((function, checker.node_spans))
    }

    /// The buffer of the body at `span`. A `let` becomes one node for each binding, so the buffer may be larger
    /// than the syntax tree.
    fn finish_body(builder: AstBuilder, span: Span) -> Result<AstBuffer, CheckError> {
        match builder.finish() {
            Ok(body) => Ok(body),
            Err(AstError::Tree(TreeError::TooManyNodes)) => Err(CheckErrorKind::TooManyNodes.at(span)),
            // Every node is pushed after its children, so anything else is a bug in the checker.
            Err(error) => panic!("the checker built a malformed tree: {error}"),
        }
    }

    /// Adds the node `spec`, which was written at `span`.
    fn push(&mut self, spec: NodeSpec, span: Span) {
        self.node_spans.push(span);
        self.builder = take(&mut self.builder).push(spec);
    }

    /// Adds the nodes of the expression to the builder, and returns the type of the last one.
    fn check_expression<'tree>(&mut self, root: ExpressionNode<'tree>) -> Result<TypeId, CheckError> {
        let mut frames: Vec<Frame<'tree, 'context>> = Vec::new();
        let mut expression: ExpressionNode<'tree> = root;
        loop {
            let mut frame: Frame<'tree, 'context> = match self.enter(expression)? {
                Entered::Branch(frame) => frame,
                Entered::Leaf(type_id) => match frames.pop() {
                    None => return Ok(type_id),
                    Some(mut parent) => {
                        self.accept(&mut parent, type_id)?;
                        parent
                    }
                },
            };
            // Leave every frame whose children have all been checked.
            expression = loop {
                if let Some(child) = frame.next_child() {
                    frames.push(frame);
                    break child;
                }
                let type_id: TypeId = self.leave(frame)?;
                let Some(parent): Option<Frame<'tree, 'context>> = frames.pop() else {
                    return Ok(type_id);
                };
                frame = parent;
                self.accept(&mut frame, type_id)?;
            };
        }
    }

    /// Checks what can be checked of an expression before its children.
    fn enter<'tree>(&mut self, expression: ExpressionNode<'tree>) -> Result<Entered<'tree, 'context>, CheckError> {
        let span: Span = expression.span();
        let children: Vec<ExpressionNode<'tree>> = expression.children().collect();
        let pending: PendingExpression<'tree, 'context> = match expression.kind() {
            ExpressionKind::Literal(literal) => {
                self.push(NodeSpec::literal(literal.clone()), span);
                return Ok(Entered::Leaf(literal.type_id()));
            }
            ExpressionKind::Variable(name) => return self.check_variable(name, span).map(Entered::Leaf),
            ExpressionKind::FieldAccess { field } => PendingExpression::FieldAccess(field),
            ExpressionKind::Call { function } => self.enter_call(function, children.len(), span)?,
            ExpressionKind::Construct { constructor } => self.enter_construct(constructor, children.len(), span)?,
            ExpressionKind::Let { bindings } => {
                if let Some(first) = bindings.first() {
                    self.require_undefined(first.item().name())?;
                }
                PendingExpression::Let(bindings)
            }
            ExpressionKind::If => PendingExpression::If,
            ExpressionKind::Match { arms } => {
                if arms.is_empty() {
                    return Err(CheckErrorKind::NoMatchArms.at(span));
                }
                PendingExpression::Match {
                    arms,
                    patterns: Vec::new(),
                    bound_names: Vec::new(),
                }
            }
        };
        Ok(Entered::Branch(Frame {
            span,
            children,
            child_type_ids: Vec::new(),
            pending,
        }))
    }

    fn check_variable(&mut self, name: &VariableName, span: Span) -> Result<TypeId, CheckError> {
        let Some(&type_id): Option<&TypeId> = self.scope.get(name) else {
            return Err(CheckErrorKind::UnknownVariable(name.clone()).at(span));
        };
        self.push(NodeSpec::variable(name.clone(), type_id), span);
        Ok(type_id)
    }

    /// A function of the program, or else a built-in function.
    fn enter_call<'tree>(
        &mut self,
        function: &'tree Spanned<FunctionName>,
        argument_count: usize,
        span: Span,
    ) -> Result<PendingExpression<'tree, 'context>, CheckError> {
        let signature_table: &'context SignatureTable = self.signature_table;
        let argument_count: Arity = Arity::of(argument_count);
        let Some(signature): Option<&FunctionSignature> = signature_table.get(function.item()) else {
            let builtin: Builtin = Builtin::from_name(function.item())
                .ok_or_else(|| self.uncallable(function.item()).at(function.span()))?;
            CheckErrorKind::require_argument_count(
                || ArgumentRecipient::Call(Callee::Builtin(builtin)),
                builtin.arity(),
                argument_count,
            )
            .map_err(|kind: CheckErrorKind| kind.at(span))?;
            return Ok(PendingExpression::Operation(builtin));
        };
        let parameter_count: Arity = Arity::of(signature.parameters().len());
        CheckErrorKind::require_argument_count(
            || ArgumentRecipient::Call(Callee::Function(function.item().clone())),
            parameter_count,
            argument_count,
        )
        .map_err(|kind: CheckErrorKind| kind.at(span))?;
        Ok(PendingExpression::Call {
            function: function.item(),
            signature,
        })
    }

    /// Why there is no function of this name to call.
    fn uncallable(&self, name: &FunctionName) -> CheckErrorKind {
        if name == self.function_name {
            CheckErrorKind::Recursion(name.clone())
        } else {
            CheckErrorKind::UnknownFunction(name.clone())
        }
    }

    fn enter_construct<'tree>(
        &self,
        name: &Spanned<ConstructorName>,
        argument_count: usize,
        span: Span,
    ) -> Result<PendingExpression<'tree, 'context>, CheckError> {
        let constructor: Constructor =
            Constructor::resolve(self.lookup, name.item()).map_err(|kind: CheckErrorKind| kind.at(name.span()))?;
        let argument_count: Arity = Arity::of(argument_count);
        CheckErrorKind::require_argument_count(|| constructor.recipient(), constructor.arity(), argument_count)
            .map_err(|kind: CheckErrorKind| kind.at(span))?;
        Ok(PendingExpression::Construct(constructor))
    }

    /// Takes in the type of the child that has just been checked, and prepares for the next one.
    fn accept(&mut self, frame: &mut Frame<'_, '_>, type_id: TypeId) -> Result<(), CheckError> {
        let index: usize = frame.child_type_ids.len();
        frame.child_type_ids.push(type_id);
        let span: Span = frame.children[index].span();
        match &mut frame.pending {
            PendingExpression::FieldAccess(_) | PendingExpression::Operation(_) => Ok(()),
            PendingExpression::Call { signature, .. } => {
                let parameter: &ParameterDefinition = &signature.parameters()[index];
                self.lookup.expect_type(type_id, parameter.type_id(), span)
            }
            PendingExpression::Construct(constructor) => {
                self.lookup
                    .expect_type(type_id, constructor.part_type_ids()[index], span)
            }
            PendingExpression::Let(bindings) => self.accept_binding(bindings, index, &frame.child_type_ids),
            PendingExpression::If => match index {
                0 => self.lookup.expect_type(type_id, TypeId::BOOL, span),
                1 => Ok(()),
                _ => {
                    let consequent_type_id: TypeId = frame.child_type_ids[1];
                    self.lookup.expect_type(type_id, consequent_type_id, span)
                }
            },
            PendingExpression::Match {
                arms,
                patterns,
                bound_names,
            } => self.accept_match_child(arms, patterns, bound_names, index, &frame.child_type_ids, span),
        }
    }

    /// Takes in the scrutinee or an arm body of a `match`, and brings the variables of the next arm into scope.
    fn accept_match_child(
        &mut self,
        arms: &[Spanned<MatchArm>],
        patterns: &mut Vec<MatchPattern>,
        bound_names: &mut Vec<VariableName>,
        index: usize,
        child_type_ids: &[TypeId],
        span: Span,
    ) -> Result<(), CheckError> {
        for name in bound_names.drain(..) {
            self.scope.remove(&name);
        }
        if index > 0 {
            self.lookup
                .expect_type(child_type_ids[index], child_type_ids[1], span)?;
        }
        // The child at `index` is followed by the body of the arm at `index`.
        if let Some(arm) = arms.get(index) {
            let (pattern, bindings): (MatchPattern, Vec<(VariableName, TypeId)>) =
                self.check_pattern(arm.item(), child_type_ids[0])?.into_parts();
            patterns.push(pattern);
            for (name, bound_type_id) in bindings {
                bound_names.push(name.clone());
                self.scope.insert(name, bound_type_id);
            }
        }
        Ok(())
    }

    /// The bindings of one `let` do not see each other, and no name may be defined while it is already in scope.
    /// The bindings come into scope together, once the last value has been checked.
    fn accept_binding(
        &mut self,
        bindings: &[Spanned<LetBinding>],
        index: usize,
        value_type_ids: &[TypeId],
    ) -> Result<(), CheckError> {
        // The child after the last value is the body.
        let Some(binding): Option<&Spanned<LetBinding>> = bindings.get(index) else {
            return Ok(());
        };
        self.pending_let_names.insert(binding.item().name().item().clone());
        if let Some(next) = bindings.get(index + 1) {
            // Before its value is checked, so that errors are reported in the order of the source.
            self.require_undefined(next.item().name())?;
        } else {
            for (binding, &value_type_id) in bindings.iter().zip(value_type_ids) {
                let name: &VariableName = binding.item().name().item();
                self.pending_let_names.remove(name);
                self.scope.insert(name.clone(), value_type_id);
            }
        }
        Ok(())
    }

    fn require_undefined(&self, name: &Spanned<VariableName>) -> Result<(), CheckError> {
        if self.is_defined(name.item()) {
            return Err(CheckErrorKind::VariableAlreadyDefined(name.item().clone()).at(name.span()));
        }
        Ok(())
    }

    /// Whether defining `name` now would clash with a variable that is in scope or about to be.
    fn is_defined(&self, name: &VariableName) -> bool {
        self.scope.contains_key(name) || self.pending_let_names.contains(name)
    }

    fn check_pattern(&self, arm: &MatchArm, matched_type_id: TypeId) -> Result<CheckedPattern, CheckError> {
        PatternChecker::check(
            self.lookup,
            |name: &VariableName| self.is_defined(name),
            arm.pattern(),
            matched_type_id,
        )
    }

    /// Adds the nodes of an expression whose children have all been checked, and returns its type.
    fn leave(&mut self, frame: Frame<'_, '_>) -> Result<TypeId, CheckError> {
        match frame.pending {
            PendingExpression::FieldAccess(field) => {
                let instance_type_id: TypeId = frame.child_type_ids[0];
                let instance_span: Span = frame.children[0].span();
                self.leave_field_access(field, instance_type_id, instance_span, frame.span)
            }
            PendingExpression::Call { function, signature } => {
                let return_type_id: TypeId = signature.return_type_id();
                let argument_count: Arity = Arity::of(frame.child_type_ids.len());
                self.push(
                    NodeSpec::function_call(function.clone(), return_type_id, argument_count),
                    frame.span,
                );
                Ok(return_type_id)
            }
            PendingExpression::Construct(constructor) => {
                self.push(
                    NodeSpec::construct(constructor.kind(), constructor.type_id(), constructor.arity()),
                    frame.span,
                );
                Ok(constructor.type_id())
            }
            PendingExpression::Operation(builtin) => self.leave_operation(builtin, &frame.child_type_ids, frame.span),
            PendingExpression::Let(bindings) => {
                let body_type_id: TypeId = frame.child_type_ids[bindings.len()];
                for binding in bindings.iter().rev() {
                    let name: &VariableName = binding.item().name().item();
                    self.scope.remove(name);
                    self.push(NodeSpec::local_let(name.clone(), body_type_id), frame.span);
                }
                Ok(body_type_id)
            }
            PendingExpression::If => {
                let consequent_type_id: TypeId = frame.child_type_ids[1];
                self.push(NodeSpec::conditional(consequent_type_id), frame.span);
                Ok(consequent_type_id)
            }
            PendingExpression::Match { arms, patterns, .. } => {
                let scrutinee_type_id: TypeId = frame.child_type_ids[0];
                match MatchCoverage::find_flaw(self.lookup, &patterns, scrutinee_type_id) {
                    None => {}
                    Some(CoverageFlaw::UnreachableArm { position }) => {
                        let span: Span = arms[position].item().pattern().root().span();
                        return Err(CheckErrorKind::UnreachableArm.at(span));
                    }
                    Some(CoverageFlaw::Uncovered { witness }) => {
                        return Err(CheckErrorKind::NonExhaustiveMatch { witness }.at(frame.span));
                    }
                }
                let first_body_type_id: TypeId = frame.child_type_ids[1];
                let node: NodeSpec = NodeSpec::match_arms(patterns, first_body_type_id)
                    .expect("a `match` without arms is refused when it is entered");
                self.push(node, frame.span);
                Ok(first_body_type_id)
            }
        }
    }

    fn leave_field_access(
        &mut self,
        field: &Spanned<FieldName>,
        instance_type_id: TypeId,
        instance_span: Span,
        span: Span,
    ) -> Result<TypeId, CheckError> {
        let instance_kind: Arc<TypeKind> = self.lookup.kind_of(instance_type_id);
        let TypeKind::Struct(definition) = &*instance_kind else {
            return Err(CheckErrorKind::NotAStruct(instance_kind.name()).at(instance_span));
        };
        let Some((field_index, found)): Option<(FieldIndex, &FieldDef)> = definition.field(field.item()) else {
            let kind: CheckErrorKind = CheckErrorKind::UnknownField {
                struct_name: definition.name().clone(),
                field_name: field.item().clone(),
            };
            return Err(kind.at(field.span()));
        };
        self.push(NodeSpec::field_access(field_index, found.type_id()), span);
        Ok(found.type_id())
    }

    fn leave_operation(
        &mut self,
        builtin: Builtin,
        operand_type_ids: &[TypeId],
        span: Span,
    ) -> Result<TypeId, CheckError> {
        let Some(result_type_id): Option<TypeId> =
            BuiltinSignature::result_type_of(builtin, operand_type_ids, self.lookup)
        else {
            let kind: CheckErrorKind = CheckErrorKind::InvalidOperands {
                builtin,
                found: operand_type_ids
                    .iter()
                    .map(|&type_id: &TypeId| self.lookup.name_of(type_id))
                    .collect(),
            };
            return Err(kind.at(span));
        };
        self.push(NodeSpec::builtin_call(builtin, result_type_id), span);
        Ok(result_type_id)
    }
}

#[cfg(test)]
mod tests {
    use super::BodyChecker;
    use crate::checker::Checker;
    use crate::error::{CheckError, CheckErrorKind};
    use crate::module::Module;
    use carbide_ast::{AstBuilder, Callee, ConstructorKind, NodeKind, NodeLimit, NodeRef};
    use carbide_parser::DefinitionTree;

    impl BodyChecker<'_> {
        /// The kind of each node of the body of the last function, in post-order, described briefly.
        fn shape(module: &Module) -> Vec<String> {
            module
                .functions()
                .last()
                .unwrap()
                .body()
                .node_refs()
                .map(|node: NodeRef<'_>| match node.kind() {
                    NodeKind::Literal(_) => String::from("literal"),
                    NodeKind::Variable(name) => name.to_string(),
                    NodeKind::Call(Callee::Builtin(builtin)) => builtin.to_string(),
                    NodeKind::Call(Callee::Function(name)) => format!("call {name}"),
                    NodeKind::Let(name) => format!("let {name}"),
                    NodeKind::If => String::from("if"),
                    NodeKind::Construct(_) => String::from("construct"),
                    NodeKind::FieldAccess(_) => String::from("field"),
                    NodeKind::Match(patterns) => format!("match {}", patterns.len()),
                })
                .collect()
        }
    }

    #[test]
    fn test_let_becomes_one_node_for_each_binding() {
        let module: Module = Checker::accept("(function f () Int32 (let ((a 1i32) (b 2i32)) (+ a b)))");
        assert_eq!(
            BodyChecker::shape(&module),
            ["literal", "literal", "a", "b", "+", "let b", "let a"]
        );
        let root: NodeRef<'_> = module.functions()[0].body().root();
        assert_eq!(root.children().count(), 2);
    }

    #[test]
    fn test_let_without_bindings_is_its_body() {
        let module: Module = Checker::accept("(function f () Int32 (let () 1i32))");
        assert_eq!(BodyChecker::shape(&module), ["literal"]);
    }

    #[test]
    fn test_calls_and_constructions() {
        let module: Module = Checker::accept(
            "(struct P (x Int32))
             (function add ((a Int32) (b Int32)) Int32 (+ a b))
             (function one () Int32 1i32) (function two () Int32 2i32)
             (function f () Int32 (let ((p (P (two)))) (add p.x (one))))",
        );
        assert_eq!(
            BodyChecker::shape(&module),
            ["call two", "construct", "p", "field", "call one", "call add", "let p"]
        );
        let value: NodeRef<'_> = module.functions()[3].body().root().children().next().unwrap();
        assert_eq!(value.kind(), &NodeKind::Construct(ConstructorKind::Struct));
    }

    #[test]
    fn test_match_has_its_scrutinee_and_then_its_bodies() {
        let module: Module = Checker::accept(
            "(enum E (A Int32) (B))
             (function f ((e E)) Int32 (match e ((E::A x) x) (E::B (if true 1i32 2i32))))",
        );
        assert_eq!(
            BodyChecker::shape(&module),
            ["e", "x", "literal", "literal", "literal", "if", "match 2"]
        );
    }

    #[test]
    fn test_arms_may_reuse_the_names_of_other_arms() {
        Checker::accept(
            "(enum E (A Int32) (B Bool))
             (function f ((e E)) Bool (match e ((E::A x) (== x 1i32)) ((E::B x) x)))",
        );
    }

    #[test]
    fn test_names_may_be_reused_after_their_scope() {
        Checker::accept(
            "(function f () Int32 (+ (let ((a 1i32)) a) (let ((a 2i32)) a)))
             (function sqrt_of ((sqrt Int32)) Int32 sqrt)",
        );
    }

    #[test]
    fn test_invalid_expressions() {
        // The body starts in column 34 of the second line.
        let redefined: &str = "is already defined, and a name cannot be defined twice at once";
        for (body, column, message) in [
            ("y", 34, String::from("Variable `y` is not defined")),
            (
                "(let ((a 1i32) (b a)) b)",
                52,
                String::from("Variable `a` is not defined"),
            ),
            ("(let ((x 1i32)) x)", 41, format!("Variable `x` {redefined}")),
            ("(let ((a 1i32) (a 2i32)) a)", 50, format!("Variable `a` {redefined}")),
            (
                "(let ((a 1i32) (b (let ((a 2i32)) a))) a)",
                59,
                format!("Variable `a` {redefined}"),
            ),
            (
                "(let ((a 1i32)) (let ((a 2i32)) a))",
                57,
                format!("Variable `a` {redefined}"),
            ),
            (
                "(let ((a 1i32)) (match a (x x)))",
                60,
                format!("Variable `x` {redefined}"),
            ),
            ("(let ((x missing)) x)", 41, format!("Variable `x` {redefined}")),
            (
                "(let ((a 1i32) (a missing)) a)",
                50,
                format!("Variable `a` {redefined}"),
            ),
            (
                "(let ((a 1i32) (b (match 1i32 (a a)))) b)",
                65,
                format!("Variable `a` {redefined}"),
            ),
            (
                "(missing)",
                35,
                String::from("Function `missing` is not defined at this point"),
            ),
            (
                "(g 1i32 2i32)",
                34,
                String::from("Wrong number of arguments for `g`: expected 1, found 2"),
            ),
            ("(g true)", 37, String::from("Expected type `Int32`, found `Bool`")),
            (
                "(if (+ x x) x x)",
                38,
                String::from("Expected type `Bool`, found `Int32`"),
            ),
            ("(if 1i32 x x)", 38, String::from("Expected type `Bool`, found `Int32`")),
            (
                "(if true x false)",
                45,
                String::from("Expected type `Int32`, found `Bool`"),
            ),
            ("true", 34, String::from("Expected type `Int32`, found `Bool`")),
            (
                "x.a",
                34,
                String::from("Type `Int32` is not a struct, so it has no fields"),
            ),
            ("(match x)", 34, String::from("A `match` needs at least one arm")),
            (
                "(match x (y y) (z true))",
                52,
                String::from("Expected type `Int32`, found `Bool`"),
            ),
        ] {
            let source: String = format!("(function g ((a Int32)) Int32 a)\n(function f ((x Int32)) Int32    {body})");
            assert_eq!(Checker::reject(&source), format!("2:{column}: {message}"), "{body}");
        }
    }

    #[test]
    fn test_unknown_field() {
        assert_eq!(
            Checker::reject("(struct P (x Int32)) (function f ((p P)) Int32 p.y)"),
            "1:50: Struct `P` has no field `y`"
        );
    }

    #[test]
    fn test_first_error_is_the_one_reported() {
        assert_eq!(
            Checker::reject("(function f () Int32 (+ (let ((a b)) a) c))"),
            "1:34: Variable `b` is not defined"
        );
    }

    #[test]
    fn test_bodies_keep_the_limit_of_the_parse() {
        // One form for each field access becomes four nodes of syntax, so the expression needs more nodes than the
        // forms of the source. Every `let` binding after the first then adds a node that the syntax does not have.
        const BINDINGS: u32 = 100;
        let bindings: String = (0..BINDINGS).map(|index: u32| format!("(x{index} c.b.a.v)")).collect();
        let source: String = format!(
            "(struct A (v Int32)) (struct B (a A)) (struct C (b B)) (function f ((c C)) Int32 (let ({bindings}) x0))"
        );
        let syntax_nodes: u32 = 4 * BINDINGS + 2;
        let body_nodes: u32 = syntax_nodes + BINDINGS - 1;
        let check: &dyn Fn(u32) -> Result<Module, CheckError> =
            &|limit: u32| Checker::check(&DefinitionTree::parse_within(&source, NodeLimit::new(limit)).unwrap());
        for limit in [syntax_nodes, body_nodes - 1] {
            assert_eq!(check(limit).err().unwrap().kind(), &CheckErrorKind::TooManyNodes);
        }
        let module: Module = check(body_nodes).unwrap();
        assert_eq!(module.functions()[0].body().limit(), NodeLimit::new(body_nodes));
    }

    #[test]
    #[should_panic(expected = "the checker built a malformed tree")]
    fn test_body_that_is_not_a_tree() {
        let tree: DefinitionTree = DefinitionTree::parse("(function f () Void ())").unwrap();
        let _ = BodyChecker::finish_body(AstBuilder::new(), tree.definitions()[0].span());
    }

    #[test]
    fn test_deeply_nested_expression() {
        const DEPTH: usize = 200_000;
        let source: String = format!(
            "(function f ((c Bool)) Int32 {}1i32{})",
            "(if c (+ 1i32 ".repeat(DEPTH),
            ") 2i32)".repeat(DEPTH)
        );
        let module: Module = Checker::accept(&source);
        assert_eq!(module.functions()[0].body().node_refs().len(), 5 * DEPTH + 1);
    }
}

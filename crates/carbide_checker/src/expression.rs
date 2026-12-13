use crate::builtin::Builtins;
use crate::call_graph::CallSite;
use crate::constructor::ResolvedConstructor;
use crate::error::{CheckError, CheckErrorKind};
use crate::exhaustiveness::Exhaustiveness;
use crate::function_table::{FunctionSignature, FunctionTable};
use crate::pattern::{CheckedPattern, PatternChecker};
use crate::type_lookup::TypeLookup;
use carbide_ast::{
    AstBuffer, AstBuilder, AstError, Builtin, ChildCount, FunctionDefinition, FunctionName, MatchPattern, NodeSpec,
    ParameterDefinition, PatternConstructor, VariableName,
};
use carbide_parser::{
    ConstructorName, Expression, ExpressionKind, FunctionDeclaration, LetBinding, MatchArm, Span, Spanned,
};
use carbide_types::{FieldDef, FieldName, TypeId, TypeKind};
use smol_str::format_smolstr;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// A function whose body has been checked, with the calls that the body makes.
pub(crate) struct CheckedFunction {
    definition: FunctionDefinition,
    call_sites: Vec<CallSite>,
}

impl CheckedFunction {
    pub(crate) fn into_parts(self) -> (FunctionDefinition, Vec<CallSite>) {
        (self.definition, self.call_sites)
    }
}

/// Checks the body of one function, building its typed `AstBuffer` as it goes. Every node is added after its
/// children, so the root is the last node.
pub(crate) struct BodyChecker<'context> {
    lookup: TypeLookup<'context>,
    functions: &'context FunctionTable,
    caller: FunctionName,
    builder: AstBuilder,
    scope: HashMap<VariableName, TypeId>,
    /// Names of the `let` bindings before the value being checked. They are not visible yet, but the value ends up
    /// inside their `LocalLet` nodes, so defining one of them again there would nest a second binding of the name
    /// inside the first.
    reserved: HashSet<VariableName>,
    call_sites: Vec<CallSite>,
}

impl<'context> BodyChecker<'context> {
    /// Checks `declaration`, whose signature must be in `functions`.
    pub(crate) fn check_function(
        declaration: &FunctionDeclaration,
        lookup: TypeLookup<'context>,
        functions: &'context FunctionTable,
    ) -> Result<CheckedFunction, CheckError> {
        let name: &FunctionName = declaration.name().item();
        let signature: &FunctionSignature = functions
            .signature(name)
            .expect("the signature of every function was collected");
        let mut checker: Self = Self {
            lookup,
            functions,
            caller: name.clone(),
            builder: AstBuilder::new(),
            scope: signature
                .parameters()
                .iter()
                .map(|parameter: &ParameterDefinition| (parameter.name().clone(), parameter.type_id()))
                .collect(),
            reserved: HashSet::new(),
            call_sites: Vec::new(),
        };
        let body_type_id: TypeId = checker.check_expression(declaration.body())?;
        checker.expect_type(body_type_id, signature.return_type_id(), declaration.body().span())?;
        let body: AstBuffer = checker.builder.finish().map_err(|error: AstError| match error {
            AstError::DepthLimitExceeded { maximum } => {
                CheckError::new(CheckErrorKind::ExpressionTooDeep { maximum }, declaration.body().span())
            }
            other => panic!("the checker builds well-formed trees: {other}"),
        })?;
        Ok(CheckedFunction {
            definition: FunctionDefinition::new(
                name.clone(),
                signature.parameters().to_vec(),
                signature.return_type_id(),
                body,
            ),
            call_sites: checker.call_sites,
        })
    }

    fn push(&mut self, spec: NodeSpec) {
        self.builder.push(spec);
    }

    /// Fails unless `found` is the expected type.
    fn expect_type(&self, found: TypeId, expected: TypeId, span: Span) -> Result<(), CheckError> {
        if found == expected {
            Ok(())
        } else {
            Err(CheckError::new(self.lookup.mismatch(expected, found), span))
        }
    }

    /// Adds the nodes of `expression` to the builder, children first, and returns the type of the last one.
    fn check_expression(&mut self, expression: &Expression) -> Result<TypeId, CheckError> {
        let span: Span = expression.span();
        match expression.item() {
            ExpressionKind::Literal(literal) => {
                self.push(NodeSpec::literal(literal.clone()));
                Ok(literal.type_id())
            }
            ExpressionKind::Variable(name) => self.check_variable(name, span),
            ExpressionKind::FieldAccess { instance, field } => self.check_field_access(instance, field),
            ExpressionKind::Call { function, arguments } => self.check_call(function, arguments, span),
            ExpressionKind::Construct { constructor, arguments } => self.check_construct(constructor, arguments, span),
            ExpressionKind::Let { bindings, body } => self.check_let(bindings, body),
            ExpressionKind::If {
                condition,
                consequent,
                alternative,
            } => self.check_if(condition, consequent, alternative),
            ExpressionKind::Match { scrutinee, arms } => self.check_match(scrutinee, arms, span),
        }
    }

    fn check_variable(&mut self, name: &VariableName, span: Span) -> Result<TypeId, CheckError> {
        let Some(&type_id) = self.scope.get(name) else {
            return Err(CheckError::new(CheckErrorKind::UnknownVariable(name.clone()), span));
        };
        self.push(NodeSpec::variable(name.clone(), type_id));
        Ok(type_id)
    }

    fn check_field_access(&mut self, instance: &Expression, field: &Spanned<FieldName>) -> Result<TypeId, CheckError> {
        let instance_type_id: TypeId = self.check_expression(instance)?;
        let instance_kind: Arc<TypeKind> = self.lookup.kind_of(instance_type_id);
        let TypeKind::Struct(definition) = &*instance_kind else {
            let kind: CheckErrorKind = CheckErrorKind::NotAStruct(self.lookup.name_of(instance_type_id));
            return Err(CheckError::new(kind, instance.span()));
        };
        let Some(field_index) = definition
            .fields()
            .iter()
            .position(|candidate: &FieldDef| candidate.name() == field.item())
        else {
            let kind: CheckErrorKind = CheckErrorKind::UnknownField {
                struct_name: format_smolstr!("{}", definition.name()),
                field_name: field.item().clone(),
            };
            return Err(CheckError::new(kind, field.span()));
        };
        let field_type_id: TypeId = definition.fields()[field_index].type_id();
        let field_index: u16 = u16::try_from(field_index).expect("structs have at most `u16::MAX` fields");
        self.push(NodeSpec::field_access(field_index, field_type_id));
        Ok(field_type_id)
    }

    fn check_call(
        &mut self,
        function: &Spanned<FunctionName>,
        arguments: &[Expression],
        span: Span,
    ) -> Result<TypeId, CheckError> {
        let functions: &'context FunctionTable = self.functions;
        if let Some(signature) = functions.signature(function.item()) {
            self.check_function_call(function, signature, arguments, span)
        } else if let Some(builtin) = Builtin::from_name(function.item()) {
            self.check_builtin_call(builtin, arguments, span)
        } else {
            let kind: CheckErrorKind = CheckErrorKind::UnknownFunction(function.item().clone());
            Err(CheckError::new(kind, function.span()))
        }
    }

    fn check_function_call(
        &mut self,
        function: &Spanned<FunctionName>,
        signature: &FunctionSignature,
        arguments: &[Expression],
        span: Span,
    ) -> Result<TypeId, CheckError> {
        let parameters: &[ParameterDefinition] = signature.parameters();
        CheckError::require_argument_count(
            &format_smolstr!("{}", function.item()),
            parameters.len(),
            arguments.len(),
            span,
        )?;
        for (argument, parameter) in arguments.iter().zip(parameters) {
            let argument_type_id: TypeId = self.check_expression(argument)?;
            self.expect_type(argument_type_id, parameter.type_id(), argument.span())?;
        }
        self.call_sites.push(CallSite::new(
            self.caller.clone(),
            function.item().clone(),
            function.span(),
        ));
        self.push(NodeSpec::function_call(
            function.item().clone(),
            signature.return_type_id(),
            ChildCount::of_len(arguments.len()),
        ));
        Ok(signature.return_type_id())
    }

    fn check_builtin_call(
        &mut self,
        builtin: Builtin,
        arguments: &[Expression],
        span: Span,
    ) -> Result<TypeId, CheckError> {
        let mut argument_type_ids: Vec<TypeId> = Vec::new();
        for argument in arguments {
            argument_type_ids.push(self.check_expression(argument)?);
        }
        let result_type_id: TypeId =
            Builtins::result_type(builtin, &argument_type_ids).map_err(|requirement: &'static str| {
                let kind: CheckErrorKind = CheckErrorKind::InvalidOperands {
                    builtin,
                    requirement,
                    found: self.describe_types(&argument_type_ids),
                };
                CheckError::new(kind, span)
            })?;
        self.push(NodeSpec::builtin_call(builtin, result_type_id));
        Ok(result_type_id)
    }

    /// The types written in a list such as "`Int32` and `Bool`", or "no operands" for none.
    fn describe_types(&self, type_ids: &[TypeId]) -> String {
        if type_ids.is_empty() {
            return "no operands".to_string();
        }
        let names: Vec<String> = type_ids
            .iter()
            .map(|&type_id: &TypeId| format!("`{}`", self.lookup.name_of(type_id)))
            .collect();
        names.join(", ")
    }

    fn check_construct(
        &mut self,
        constructor: &Spanned<ConstructorName>,
        arguments: &[Expression],
        span: Span,
    ) -> Result<TypeId, CheckError> {
        let resolved: ResolvedConstructor = ResolvedConstructor::resolve(self.lookup, constructor.item())
            .map_err(|kind: CheckErrorKind| CheckError::new(kind, constructor.span()))?;
        CheckError::require_argument_count(
            resolved.display_name(),
            resolved.part_type_ids().len(),
            arguments.len(),
            span,
        )?;
        for (argument, &part_type_id) in arguments.iter().zip(resolved.part_type_ids()) {
            let argument_type_id: TypeId = self.check_expression(argument)?;
            self.expect_type(argument_type_id, part_type_id, argument.span())?;
        }
        let child_count: ChildCount = ChildCount::of_len(arguments.len());
        let constructor: PatternConstructor = resolved.constructor();
        self.push(match constructor {
            PatternConstructor::NewType { new_type_id } => NodeSpec::construct_new_type(new_type_id),
            PatternConstructor::Struct { struct_type_id } => NodeSpec::construct_struct(struct_type_id, child_count),
            PatternConstructor::Variant {
                enum_type_id,
                variant_index,
            } => NodeSpec::construct_enum(enum_type_id, variant_index, child_count),
        });
        Ok(constructor.type_id())
    }

    /// The bindings of one `let` do not see each other, and no name may be defined while it is already in scope.
    /// Each binding becomes a `LocalLet` node around the nodes of the bindings after it and the body.
    fn check_let(&mut self, bindings: &[LetBinding], body: &Expression) -> Result<TypeId, CheckError> {
        let mut bound: Vec<(VariableName, TypeId)> = Vec::new();
        for binding in bindings {
            let value_type_id: TypeId = self.check_expression(binding.value())?;
            let name: &Spanned<VariableName> = binding.name();
            if self.is_defined(name.item()) {
                let kind: CheckErrorKind = CheckErrorKind::VariableAlreadyDefined(name.item().clone());
                return Err(CheckError::new(kind, name.span()));
            }
            self.reserved.insert(name.item().clone());
            bound.push((name.item().clone(), value_type_id));
        }
        for (name, _) in &bound {
            self.reserved.remove(name);
        }
        for (name, value_type_id) in &bound {
            self.scope.insert(name.clone(), *value_type_id);
        }
        let body_type_id: TypeId = self.check_expression(body)?;
        for (name, _) in bound.into_iter().rev() {
            self.scope.remove(&name);
            self.push(NodeSpec::local_let(name, body_type_id));
        }
        Ok(body_type_id)
    }

    /// Whether defining `name` now would clash with a variable that is in scope or about to be.
    fn is_defined(&self, name: &VariableName) -> bool {
        self.scope.contains_key(name) || self.reserved.contains(name)
    }

    fn check_if(
        &mut self,
        condition: &Expression,
        consequent: &Expression,
        alternative: &Expression,
    ) -> Result<TypeId, CheckError> {
        let condition_type_id: TypeId = self.check_expression(condition)?;
        self.expect_type(condition_type_id, TypeId::BOOL, condition.span())?;
        let consequent_type_id: TypeId = self.check_expression(consequent)?;
        let alternative_type_id: TypeId = self.check_expression(alternative)?;
        self.expect_type(alternative_type_id, consequent_type_id, alternative.span())?;
        self.push(NodeSpec::if_branch(consequent_type_id));
        Ok(consequent_type_id)
    }

    fn check_match(&mut self, scrutinee: &Expression, arms: &[MatchArm], span: Span) -> Result<TypeId, CheckError> {
        if arms.is_empty() {
            return Err(CheckError::new(CheckErrorKind::NoMatchArms, span));
        }
        let scrutinee_type_id: TypeId = self.check_expression(scrutinee)?;
        let mut patterns: Vec<MatchPattern> = Vec::new();
        let mut result_type_id: Option<TypeId> = None;
        for arm in arms {
            let checked: CheckedPattern = PatternChecker::check(
                self.lookup,
                &self.scope,
                &self.reserved,
                arm.pattern(),
                scrutinee_type_id,
            )?;
            let body_type_id: TypeId = self.check_arm_body(&checked, arm.body())?;
            let expected_type_id: TypeId = *result_type_id.get_or_insert(body_type_id);
            self.expect_type(body_type_id, expected_type_id, arm.body().span())?;
            patterns.push(checked.pattern().clone());
        }
        let pattern_references: Vec<&MatchPattern> = patterns.iter().collect();
        if let Some(witness) = Exhaustiveness::new(self.lookup).find_uncovered(&pattern_references, scrutinee_type_id) {
            return Err(CheckError::new(CheckErrorKind::NonExhaustiveMatch { witness }, span));
        }
        let type_id: TypeId = result_type_id.expect("a match has at least one arm");
        self.push(NodeSpec::match_expression(patterns, type_id));
        Ok(type_id)
    }

    /// Checks the body of an arm with the variables that the arm's pattern binds in scope.
    fn check_arm_body(&mut self, checked: &CheckedPattern, body: &Expression) -> Result<TypeId, CheckError> {
        for (name, type_id) in checked.bindings() {
            self.scope.insert(name.clone(), *type_id);
        }
        let body_type_id: Result<TypeId, CheckError> = self.check_expression(body);
        for (name, _) in checked.bindings() {
            self.scope.remove(name);
        }
        body_type_id
    }
}

#[cfg(test)]
mod tests {
    use crate::error::CheckErrorKind;
    use crate::test_support::{body_error, module_with_body, variant_index};
    use carbide_ast::{AstBuffer, Builtin, Depth, LiteralValue, MatchPattern, Module, NodeKind, NodeRef};
    use carbide_types::TypeId;
    use smol_str::SmolStr;

    fn root_kind(module: &Module) -> NodeKind {
        module.find_function("main").unwrap().body().root().kind().clone()
    }

    fn body_of(module: &Module) -> &AstBuffer {
        module.find_function("main").unwrap().body()
    }

    fn mismatch(expected: &str, found: &str) -> CheckErrorKind {
        CheckErrorKind::TypeMismatch {
            expected: SmolStr::new(expected),
            found: SmolStr::new(found),
        }
    }

    #[test]
    fn test_literals_and_variables() {
        let module: Module = module_with_body("1.5f64");
        assert_eq!(root_kind(&module), NodeKind::Literal(LiteralValue::F64(1.5)));
        assert_eq!(body_of(&module).node_refs().len(), 1);
        assert_eq!(body_error("()"), mismatch("Float64", "()"));
        assert_eq!(body_error("flag"), mismatch("Float64", "Bool"));
        assert_eq!(body_error("missing"), CheckErrorKind::UnknownVariable("missing".into()));
    }

    #[test]
    fn test_parameter_is_in_scope_with_its_type() {
        let module: Module = module_with_body("(if flag 1.0f64 2.0f64)");
        assert_eq!(body_of(&module).root().type_id(), TypeId::F64);
    }

    #[test]
    fn test_if() {
        let module: Module = module_with_body("(if flag (if flag 1.0f64 2.0f64) 3.0f64)");
        assert_eq!(body_of(&module).node_refs().len(), 7);
        assert_eq!(body_error("(if count 1.0f64 2.0f64)"), mismatch("Bool", "Int32"));
        assert_eq!(body_error("(if flag 1.0f64 2.0f32)"), mismatch("Float64", "Float32"));
        assert_eq!(body_error("(if flag 1i32 2i32)"), mismatch("Float64", "Int32"));
        let unknown: CheckErrorKind = CheckErrorKind::UnknownVariable("missing".into());
        assert_eq!(body_error("(if missing 1.0f64 2.0f64)"), unknown);
        assert_eq!(body_error("(if flag missing 2.0f64)"), unknown);
        assert_eq!(body_error("(if flag 1.0f64 missing)"), unknown);
    }

    #[test]
    fn test_let_with_zero_one_and_many_bindings() {
        let zero: Module = module_with_body("(let () 1.0f64)");
        assert_eq!(root_kind(&zero), NodeKind::Literal(LiteralValue::F64(1.0)));
        let one: Module = module_with_body("(let ((a 1.0f64)) a)");
        assert_eq!(
            root_kind(&one),
            NodeKind::LocalLet {
                variable_name: "a".into()
            }
        );
        let many: Module = module_with_body("(let ((a 1.0f64) (b 2.0f64) (c 3.0f64)) (+ a (+ b c)))");
        assert_eq!(
            root_kind(&many),
            NodeKind::LocalLet {
                variable_name: "a".into()
            }
        );
        assert_eq!(body_of(&many).depth().to_string(), "6");
        assert_eq!(body_of(&many).node_refs().len(), 11);
    }

    #[test]
    fn test_let_binds_a_value_of_any_type() {
        module_with_body("(let ((unit ()) (name \"x\") (letter 'c') (dot (Shape::Dot))) 1.0f64)");
    }

    #[test]
    fn test_let_scope() {
        assert_eq!(
            body_error("(let ((a 1.0f64) (b a)) b)"),
            CheckErrorKind::UnknownVariable("a".into())
        );
        assert_eq!(
            body_error("(+ (let ((a 1.0f64)) a) a)"),
            CheckErrorKind::UnknownVariable("a".into())
        );
        module_with_body("(+ (let ((a 1.0f64)) a) (let ((a 2.0f64)) a))");
    }

    #[test]
    fn test_let_cannot_define_a_name_twice() {
        let twice: CheckErrorKind = CheckErrorKind::VariableAlreadyDefined("a".into());
        assert_eq!(body_error("(let ((a 1.0f64) (a 2.0f64)) a)"), twice);
        assert_eq!(body_error("(let ((a 1.0f64)) (let ((a 2.0f64)) a))"), twice);
        assert_eq!(
            body_error("(let ((count 1.0f64)) count)"),
            CheckErrorKind::VariableAlreadyDefined("count".into())
        );
    }

    #[test]
    fn test_let_cannot_define_its_own_names_inside_its_values() {
        let twice: CheckErrorKind = CheckErrorKind::VariableAlreadyDefined("a".into());
        assert_eq!(body_error("(let ((a 1.0f64) (b (let ((a 2.0f64)) a))) (+ a b))"), twice);
        assert_eq!(
            body_error("(let ((a 1.0f64) (b (match shape ((Shape::Circle a) a) (other 0.0f64)))) (+ a b))"),
            twice
        );
        module_with_body("(let ((a (let ((b 1.0f64)) b)) (b 2.0f64)) (+ a b))");
        module_with_body("(+ (let ((a 1.0f64) (b 2.0f64)) (+ a b)) (let ((a 3.0f64) (b 4.0f64)) (+ a b)))");
    }

    #[test]
    fn test_field_access() {
        let module: Module = module_with_body("point.x");
        assert_eq!(root_kind(&module), NodeKind::FieldAccess { field_index: 0 });
        let module: Module = module_with_body("(let ((line (Line point point))) line.end.y)");
        assert_eq!(body_of(&module).root().type_id(), TypeId::F64);
        let nested: Module = module_with_body("(let ((line (Line point point))) (+ line.start.y line.end.x))");
        assert_eq!(nested.functions().len(), 1);
    }

    #[test]
    fn test_field_access_errors() {
        assert_eq!(
            body_error("point.z"),
            CheckErrorKind::UnknownField {
                struct_name: SmolStr::new("Point"),
                field_name: "z".into()
            }
        );
        assert_eq!(body_error("count.x"), CheckErrorKind::NotAStruct(SmolStr::new("Int32")));
        assert_eq!(body_error("shape.x"), CheckErrorKind::NotAStruct(SmolStr::new("Shape")));
        assert_eq!(
            body_error("(let ((meters (Meters 1.0f64))) meters.value)"),
            CheckErrorKind::NotAStruct(SmolStr::new("Meters"))
        );
        assert_eq!(
            body_error("point.x.y"),
            CheckErrorKind::NotAStruct(SmolStr::new("Float64"))
        );
        assert_eq!(
            body_error("missing.x"),
            CheckErrorKind::UnknownVariable("missing".into())
        );
        assert_eq!(body_error("point"), mismatch("Float64", "Point"));
    }

    #[test]
    fn test_construction_with_zero_one_and_many_arguments() {
        let empty: Module = module_with_body("(let ((empty Empty)) 1.0f64)");
        assert_eq!(empty.functions().len(), 1);
        let one: Module = module_with_body("(let ((distance (Distance (Meters 1.0f64)))) 1.0f64)");
        assert_eq!(one.functions().len(), 1);
        let many: Module = module_with_body("(let ((other (Point 1.0f64 2.0f64))) other.y)");
        assert_eq!(many.functions().len(), 1);
        let variant: Module = module_with_body("(let ((rectangle (Shape::Rectangle 1.0f64 2.0f64))) 1.0f64)");
        assert_eq!(variant.functions().len(), 1);
    }

    #[test]
    fn test_construction_node_kinds() {
        let new_type_id: fn(&Module, &str) -> TypeId =
            |module: &Module, name: &str| module.registry().find_type_id(name).unwrap();
        let module: Module =
            module_with_body("(let ((a (Meters 1.0f64)) (b (Point 1.0f64 2.0f64)) (c (Shape::Dot))) 1.0f64)");
        let buffer: &AstBuffer = body_of(&module);
        let kinds: Vec<NodeKind> = buffer
            .node_refs()
            .map(|node: NodeRef<'_>| node.kind().clone())
            .collect();
        assert!(kinds.contains(&NodeKind::ConstructNewType {
            new_type_id: new_type_id(&module, "Meters")
        }));
        assert!(kinds.contains(&NodeKind::ConstructStruct {
            struct_type_id: new_type_id(&module, "Point")
        }));
        assert!(kinds.contains(&NodeKind::ConstructEnum {
            enum_type_id: new_type_id(&module, "Shape"),
            variant_index: variant_index(module.registry(), "Shape", "Dot")
        }));
    }

    #[test]
    fn test_expression_nested_beyond_the_depth_limit() {
        let nest = |depth: u32| -> String {
            let opening: String = "(+ 1.0f64 ".repeat(depth as usize);
            format!("{opening}1.0f64{}", ")".repeat(depth as usize))
        };
        let maximum: Depth = Depth::MAXIMUM;
        let maximum_levels: u32 = maximum.to_string().parse().unwrap();
        assert_eq!(
            body_error(&nest(maximum_levels)),
            CheckErrorKind::ExpressionTooDeep { maximum }
        );
        let module: Module = module_with_body(&nest(maximum_levels - 1));
        assert_eq!(body_of(&module).depth(), maximum);
    }

    #[test]
    fn test_construction_errors() {
        assert_eq!(
            body_error("(Point 1.0f64)"),
            CheckErrorKind::ArgumentCount {
                callee: SmolStr::new("Point"),
                expected: 2,
                found: 1
            }
        );
        assert_eq!(
            body_error("Point"),
            CheckErrorKind::ArgumentCount {
                callee: SmolStr::new("Point"),
                expected: 2,
                found: 0
            }
        );
        assert_eq!(body_error("(Point 1.0f64 true)"), mismatch("Float64", "Bool"));
        assert_eq!(
            body_error("(Point 1.0f64 missing)"),
            CheckErrorKind::UnknownVariable("missing".into())
        );
        assert_eq!(body_error("(Meters 1.0f32)"), mismatch("Float64", "Float32"));
        assert_eq!(body_error("(Distance 1.0f64)"), mismatch("Meters", "Float64"));
        assert_eq!(
            body_error("(Missing)"),
            CheckErrorKind::UnknownConstructor(SmolStr::new("Missing"))
        );
        assert_eq!(
            body_error("(Shape 1.0f64)"),
            CheckErrorKind::EnumNeedsVariant(SmolStr::new("Shape"))
        );
        assert_eq!(
            body_error("(Int32 1i32)"),
            CheckErrorKind::NotConstructible(SmolStr::new("Int32"))
        );
        assert_eq!(
            body_error("(Shape::Square)"),
            CheckErrorKind::UnknownVariant {
                enum_name: SmolStr::new("Shape"),
                variant_name: SmolStr::new("Square")
            }
        );
        assert_eq!(body_error("(Shape::Circle true)"), mismatch("Float64", "Bool"));
    }

    #[test]
    fn test_builtin_calls() {
        let module: Module = module_with_body("(+ 1.0f64 (* 2.0f64 (sqrt 4.0f64)))");
        assert_eq!(body_of(&module).node_refs().len(), 6);
        module_with_body("(if (and (< 1i32 2i32) (not (= 'a' 'b'))) 1.0f64 (- 2.0f64 (/ 4.0f64 (% 5.0f64 3.0f64))))");
        module_with_body("(if (or (>= count 1i32) (xor flag (!= \"a\" \"b\"))) (sqrt 1.0f64) (sqrt 1.0f64))");
    }

    #[test]
    fn test_builtin_call_errors() {
        let invalid: fn(Builtin, &'static str, &str) -> CheckErrorKind =
            |builtin: Builtin, requirement: &'static str, found: &str| CheckErrorKind::InvalidOperands {
                builtin,
                requirement,
                found: found.to_string(),
            };
        assert_eq!(
            body_error("(+ 1.0f64 1i32)"),
            invalid(
                Builtin::Add,
                "two operands of the same numeric type",
                "`Float64`, `Int32`"
            )
        );
        assert_eq!(
            body_error("(+)"),
            invalid(Builtin::Add, "two operands of the same numeric type", "no operands")
        );
        assert_eq!(
            body_error("(+ point point)"),
            invalid(
                Builtin::Add,
                "two operands of the same numeric type",
                "`Point`, `Point`"
            )
        );
        assert_eq!(
            body_error("(if (not 1i32) 1.0f64 2.0f64)"),
            invalid(Builtin::Not, "one `Bool` operand", "`Int32`")
        );
        assert_eq!(
            body_error("(+ 1.0f64 missing)"),
            CheckErrorKind::UnknownVariable("missing".into())
        );
    }

    #[test]
    fn test_unknown_function() {
        assert_eq!(
            body_error("(missing 1.0f64)"),
            CheckErrorKind::UnknownFunction("missing".into())
        );
    }

    #[test]
    fn test_match_on_enum() {
        let module: Module = module_with_body(
            "(match shape ((Shape::Circle radius) radius) ((Shape::Rectangle width height) (* width height)) (Shape::Dot 0.0f64))",
        );
        assert!(matches!(
            root_kind(&module),
            NodeKind::Match { patterns }
                if patterns.len() == 3 && matches!(patterns[0], MatchPattern::Constructor { .. })
        ));
        assert_eq!(body_of(&module).root().children().count(), 4);
    }

    #[test]
    fn test_match_with_one_arm_and_nested_patterns() {
        module_with_body("(match point ((Point px py) (+ px py)))");
        module_with_body("(match (Distance (Meters 1.0f64)) ((Distance (Meters raw)) raw))");
        module_with_body("(match flag (anything 1.0f64))");
        module_with_body("(match shape ((Shape::Circle radius) radius) (other 0.0f64))");
    }

    #[test]
    fn test_match_bindings_are_scoped_to_their_arm() {
        assert_eq!(
            body_error("(match shape ((Shape::Circle radius) radius) (other radius))"),
            CheckErrorKind::UnknownVariable("radius".into())
        );
        assert_eq!(
            body_error("(+ (match point ((Point px py) px)) px)"),
            CheckErrorKind::UnknownVariable("px".into())
        );
        module_with_body(
            "(match shape ((Shape::Circle size) size) ((Shape::Rectangle size other) size) (Shape::Dot 0.0f64))",
        );
    }

    #[test]
    fn test_match_errors() {
        assert_eq!(body_error("(match shape)"), CheckErrorKind::NoMatchArms);
        assert_eq!(
            body_error("(match shape ((Shape::Circle radius) radius))"),
            CheckErrorKind::NonExhaustiveMatch {
                witness: "(Shape::Rectangle _ _)".to_string()
            }
        );
        assert_eq!(
            body_error("(match shape ((Shape::Circle radius) radius) (Shape::Dot 1i32) (other 2.0f64))"),
            mismatch("Float64", "Int32")
        );
        assert_eq!(
            body_error("(match shape ((Point px py) px) (other 1.0f64))"),
            mismatch("Shape", "Point")
        );
        assert_eq!(
            body_error("(match shape ((Shape::Circle count) count) (other 1.0f64))"),
            CheckErrorKind::VariableAlreadyDefined("count".into())
        );
        assert_eq!(
            body_error("(match missing (other 1.0f64))"),
            CheckErrorKind::UnknownVariable("missing".into())
        );
        assert_eq!(
            body_error("(match count (anything 1i32))"),
            mismatch("Float64", "Int32")
        );
    }
}

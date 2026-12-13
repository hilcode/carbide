use crate::builtin::Builtins;
use crate::call_graph::CallSite;
use crate::collection_builtin::CollectionBuiltins;
use crate::constructor::{option_variant_index, ResolvedConstructor, SOME};
use crate::error::{CheckError, CheckErrorKind};
use crate::exhaustiveness::Exhaustiveness;
use crate::function_table::{FunctionSignature, FunctionTable, Implementation};
use crate::pattern::{CheckedPattern, PatternChecker};
use crate::type_lookup::TypeLookup;
use carbide_ast::{
    AstBuffer, AstBuilder, AstError, BinaryOperator, Builtin, ChildCount, CollectionOperation, FunctionDefinition,
    FunctionName, FunctionReference, HigherOrder, MatchPattern, NodeSpec, Operator, ParameterDefinition,
    PatternConstructor, UnaryOperator, VariableName,
};
use carbide_parser::{
    ConstructorName, Expression, ExpressionKind, FunctionDeclaration, LetBinding, MatchArm, Span, Spanned,
    TypeReference,
};
use carbide_types::{FieldDef, FieldName, TypeId, TypeKind, VariantIndex};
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
            ExpressionKind::Empty { collection_type } => self.check_empty(collection_type),
            ExpressionKind::EmptyOption { element_type } => self.check_empty_option(element_type),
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
            match builtin {
                Builtin::Operator(operator) => self.check_operator_call(operator, arguments, span),
                Builtin::Collection(operation) => self.check_collection_call(operation, arguments, span),
                Builtin::HigherOrder(higher_order) => self.check_higher_order_call(higher_order, arguments, span),
            }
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
        let return_type_id: TypeId = signature.return_type_id();
        let argument_count: ChildCount = ChildCount::of_len(arguments.len());
        let spec: NodeSpec = match signature.implementation() {
            Implementation::Program => {
                self.call_sites.push(CallSite::new(
                    self.caller.clone(),
                    function.item().clone(),
                    function.span(),
                ));
                NodeSpec::function_call(function.item().clone(), return_type_id, argument_count)
            }
            // A host function cannot call back into the program, so it cannot be part of a cycle.
            Implementation::Host => NodeSpec::host_call(function.item().clone(), return_type_id, argument_count),
        };
        self.push(spec);
        Ok(signature.return_type_id())
    }

    fn check_operator_call(
        &mut self,
        operator: Operator,
        arguments: &[Expression],
        span: Span,
    ) -> Result<TypeId, CheckError> {
        let argument_type_ids: Vec<TypeId> = self.check_operands(arguments)?;
        let result_type_id: TypeId =
            Builtins::result_type(operator, &argument_type_ids).map_err(|requirement: &'static str| {
                self.invalid_operands(operator.into(), requirement, &argument_type_ids, span)
            })?;
        self.push(NodeSpec::operator_call(operator, result_type_id));
        Ok(result_type_id)
    }

    fn check_collection_call(
        &mut self,
        operation: CollectionOperation,
        arguments: &[Expression],
        span: Span,
    ) -> Result<TypeId, CheckError> {
        let argument_type_ids: Vec<TypeId> = self.check_operands(arguments)?;
        let result_type_id: TypeId = CollectionBuiltins::result_type(self.lookup, operation, &argument_type_ids)
            .map_err(|requirement: &'static str| {
                self.invalid_operands(operation.into(), requirement, &argument_type_ids, span)
            })?;
        self.push(NodeSpec::collection_call(
            operation,
            result_type_id,
            ChildCount::of_len(arguments.len()),
        ));
        Ok(result_type_id)
    }

    /// Checks the arguments of a call, and returns their types.
    fn check_operands(&mut self, arguments: &[Expression]) -> Result<Vec<TypeId>, CheckError> {
        arguments
            .iter()
            .map(|argument: &Expression| self.check_expression(argument))
            .collect()
    }

    fn invalid_operands(
        &self,
        builtin: Builtin,
        requirement: &'static str,
        argument_type_ids: &[TypeId],
        span: Span,
    ) -> CheckError {
        let kind: CheckErrorKind = CheckErrorKind::InvalidOperands {
            builtin,
            requirement,
            found: self.describe_types(argument_type_ids),
        };
        CheckError::new(kind, span)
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

    /// `(empty Type)`
    fn check_empty(&mut self, collection_type: &Spanned<TypeReference>) -> Result<TypeId, CheckError> {
        let type_id: TypeId = self.lookup.resolve(collection_type)?;
        let kind: Arc<TypeKind> = self.lookup.kind_of(type_id);
        let spec: NodeSpec = match &*kind {
            TypeKind::List(_) => NodeSpec::empty_list(type_id),
            TypeKind::Map(..) => NodeSpec::empty_map(type_id),
            TypeKind::Set(_) => NodeSpec::empty_set(type_id),
            _ => {
                let kind: CheckErrorKind = CheckErrorKind::NotACollectionType(self.lookup.name_of(type_id));
                return Err(CheckError::new(kind, collection_type.span()));
            }
        };
        self.push(spec);
        Ok(type_id)
    }

    /// `(Option::None Type)`
    fn check_empty_option(&mut self, element_type: &Spanned<TypeReference>) -> Result<TypeId, CheckError> {
        let element_type_id: TypeId = self.lookup.resolve(element_type)?;
        let option_type_id: TypeId = self.lookup.option_of(element_type_id);
        self.push(NodeSpec::construct_enum(
            option_type_id,
            VariantIndex::NONE,
            ChildCount::NONE,
        ));
        Ok(option_type_id)
    }

    /// `(Option::Some value)`, which has the `Option` type of its value's type.
    fn check_some(&mut self, arguments: &[Expression], span: Span) -> Result<TypeId, CheckError> {
        CheckError::require_argument_count(SOME, 1, arguments.len(), span)?;
        let value_type_id: TypeId = self.check_expression(&arguments[0])?;
        let option_type_id: TypeId = self.lookup.option_of(value_type_id);
        self.push(NodeSpec::construct_enum(
            option_type_id,
            VariantIndex::SOME,
            ChildCount::ONE,
        ));
        Ok(option_type_id)
    }

    /// `(map function list)` and `(fold function initial collection)`. The function is named, not computed, so it
    /// is part of the node and the call graph knows about it.
    fn check_higher_order_call(
        &mut self,
        higher_order: HigherOrder,
        arguments: &[Expression],
        span: Span,
    ) -> Result<TypeId, CheckError> {
        let is_fold: bool = higher_order == HigherOrder::Fold;
        CheckError::require_argument_count(higher_order.name(), if is_fold { 3 } else { 2 }, arguments.len(), span)?;
        let ExpressionKind::Variable(variable_name) = arguments[0].item() else {
            return Err(CheckError::new(
                CheckErrorKind::FunctionNameExpected { higher_order },
                arguments[0].span(),
            ));
        };
        let function: Spanned<FunctionName> =
            Spanned::new(FunctionName::new(variable_name.as_str()), arguments[0].span());
        let operand_type_ids: Vec<TypeId> = self.check_operands(&arguments[1..])?;
        let (accumulator_type_id, collection_type_id): (Option<TypeId>, TypeId) = if is_fold {
            (Some(operand_type_ids[0]), operand_type_ids[1])
        } else {
            (None, operand_type_ids[0])
        };
        let parameter_type_ids: Vec<TypeId> = CollectionBuiltins::function_parameter_types(
            self.lookup,
            higher_order,
            accumulator_type_id,
            collection_type_id,
        )
        .ok_or_else(|| {
            let requirement: &str = if is_fold {
                "a function, an initial value, and a `List`, `Set`, or `Map`"
            } else {
                "a function and a `List`"
            };
            let span: Span = arguments[arguments.len() - 1].span();
            self.invalid_operands(higher_order.into(), requirement, &[collection_type_id], span)
        })?;
        let type_id: TypeId = match accumulator_type_id {
            Some(accumulator) => {
                let (function_reference, return_type_id): (FunctionReference<BinaryOperator>, TypeId) = self
                    .resolve_function_argument(&function, &parameter_type_ids, |operator: Operator| match operator {
                        Operator::Binary(binary) => Some(binary),
                        Operator::Unary(_) => None,
                    })?;
                if return_type_id != accumulator {
                    let reason: String = format!(
                        "it returns `{}`, but the accumulated value has type `{}`",
                        self.lookup.name_of(return_type_id),
                        self.lookup.name_of(accumulator)
                    );
                    return Err(Self::invalid_function(&function, reason));
                }
                self.push(NodeSpec::fold(function_reference, accumulator));
                accumulator
            }
            None => {
                let (function_reference, return_type_id): (FunctionReference<UnaryOperator>, TypeId) = self
                    .resolve_function_argument(&function, &parameter_type_ids, |operator: Operator| match operator {
                        Operator::Unary(unary) => Some(unary),
                        Operator::Binary(_) => None,
                    })?;
                let list_type_id: TypeId = self.lookup.list_of(return_type_id);
                self.push(NodeSpec::map(function_reference, list_type_id));
                list_type_id
            }
        };
        Ok(type_id)
    }

    /// Finds the function that `map` or `fold` is given, and checks that it takes `parameter_type_ids`. Returns the
    /// function and the type of its result. `narrow` picks out the operators that the caller can use, which are the
    /// ones with the right number of operands.
    fn resolve_function_argument<O>(
        &mut self,
        function: &Spanned<FunctionName>,
        parameter_type_ids: &[TypeId],
        narrow: fn(Operator) -> Option<O>,
    ) -> Result<(FunctionReference<O>, TypeId), CheckError> {
        let functions: &'context FunctionTable = self.functions;
        if let Some(signature) = functions.signature(function.item()) {
            let declared: Vec<TypeId> = signature
                .parameters()
                .iter()
                .map(ParameterDefinition::type_id)
                .collect();
            if declared != parameter_type_ids {
                let reason: String = format!(
                    "it takes {} but is given {}",
                    self.describe_types(&declared),
                    self.describe_types(parameter_type_ids)
                );
                return Err(Self::invalid_function(function, reason));
            }
            let reference: FunctionReference<O> = match signature.implementation() {
                Implementation::Program => {
                    self.call_sites.push(CallSite::new(
                        self.caller.clone(),
                        function.item().clone(),
                        function.span(),
                    ));
                    FunctionReference::Defined(function.item().clone())
                }
                // A host function cannot call back into the program, so it cannot be part of a cycle.
                Implementation::Host => FunctionReference::Host(function.item().clone()),
            };
            return Ok((reference, signature.return_type_id()));
        }
        let operator: Operator = match Builtin::from_name(function.item()) {
            Some(Builtin::Operator(operator)) => operator,
            Some(Builtin::Collection(_) | Builtin::HigherOrder(_)) => {
                let reason: String =
                    "only functions of the program and operators such as `+` can be used here".to_owned();
                return Err(Self::invalid_function(function, reason));
            }
            None => {
                let kind: CheckErrorKind = CheckErrorKind::UnknownFunction(function.item().clone());
                return Err(CheckError::new(kind, function.span()));
            }
        };
        let invalid_operands = |requirement: &str| -> CheckError {
            let reason: String = format!(
                "it needs {requirement}, but is given {}",
                self.describe_types(parameter_type_ids)
            );
            Self::invalid_function(function, reason)
        };
        let Some(narrowed) = narrow(operator) else {
            return Err(invalid_operands(Builtins::requirement(operator)));
        };
        let result_type_id: TypeId = Builtins::result_type(operator, parameter_type_ids).map_err(invalid_operands)?;
        Ok((FunctionReference::Operator(narrowed), result_type_id))
    }

    fn invalid_function(function: &Spanned<FunctionName>, reason: String) -> CheckError {
        let kind: CheckErrorKind = CheckErrorKind::InvalidFunctionArgument {
            function: function.item().clone(),
            reason,
        };
        CheckError::new(kind, function.span())
    }

    fn check_construct(
        &mut self,
        constructor: &Spanned<ConstructorName>,
        arguments: &[Expression],
        span: Span,
    ) -> Result<TypeId, CheckError> {
        if option_variant_index(constructor.item()) == Some(VariantIndex::SOME) {
            return self.check_some(arguments, span);
        }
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
    use carbide_ast::{
        AstBuffer, BinaryOperator, Builtin, Depth, LiteralValue, MatchPattern, Module, NodeKind, NodeRef, Operator,
        UnaryOperator,
    };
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
        let empty: Module = module_with_body("(let ((nothing Empty)) 1.0f64)");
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
    fn test_operator_calls() {
        let module: Module = module_with_body("(+ 1.0f64 (* 2.0f64 (sqrt 4.0f64)))");
        assert_eq!(body_of(&module).node_refs().len(), 6);
        module_with_body("(if (and (< 1i32 2i32) (not (== 'a' 'b'))) 1.0f64 (- 2.0f64 (/ 4.0f64 (% 5.0f64 3.0f64))))");
        module_with_body("(if (or (>= count 1i32) (xor flag (!= \"a\" \"b\"))) (sqrt 1.0f64) (sqrt 1.0f64))");
    }

    #[test]
    fn test_operator_call_errors() {
        fn invalid(operator: impl Into<Operator>, requirement: &'static str, found: &str) -> CheckErrorKind {
            CheckErrorKind::InvalidOperands {
                builtin: Builtin::Operator(operator.into()),
                requirement,
                found: found.to_string(),
            }
        }
        assert_eq!(
            body_error("(+ 1.0f64 1i32)"),
            invalid(
                BinaryOperator::Add,
                "two operands of the same numeric type",
                "`Float64`, `Int32`"
            )
        );
        assert_eq!(
            body_error("(+)"),
            invalid(
                BinaryOperator::Add,
                "two operands of the same numeric type",
                "no operands"
            )
        );
        assert_eq!(
            body_error("(+ point point)"),
            invalid(
                BinaryOperator::Add,
                "two operands of the same numeric type",
                "`Point`, `Point`"
            )
        );
        assert_eq!(
            body_error("(if (not 1i32) 1.0f64 2.0f64)"),
            invalid(UnaryOperator::Not, "one `Bool` operand", "`Int32`")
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

    mod collections {
        use crate::error::CheckErrorKind;
        use crate::test_support::{
            call_sites_of, check_source, collection_error, collection_source, error_kind, module,
            module_with_collection_body,
        };
        use carbide_ast::{
            AstBuffer, BinaryOperator, Builtin, Callee, CollectionOperation, FunctionReference, HigherOrder, Module,
            NodeKind, UnaryOperator,
        };
        use carbide_types::{TypeId, TypeKind, VariantIndex};
        use smol_str::SmolStr;

        fn root_kind(module: &Module) -> NodeKind {
            module.find_function("main").unwrap().body().root().kind().clone()
        }

        fn root_type_name(module: &Module) -> SmolStr {
            let type_id: TypeId = module.find_function("main").unwrap().body().root().type_id();
            module.registry().type_name(type_id).unwrap()
        }

        fn mismatch(expected: &str, found: &str) -> CheckErrorKind {
            CheckErrorKind::TypeMismatch {
                expected: SmolStr::new(expected),
                found: SmolStr::new(found),
            }
        }

        fn invalid_function(function: &str, reason: &str) -> CheckErrorKind {
            CheckErrorKind::InvalidFunctionArgument {
                function: function.into(),
                reason: reason.to_owned(),
            }
        }

        #[test]
        fn test_empty_collections_of_each_kind() {
            for (type_name, kind) in [
                ("(List Float64)", NodeKind::EmptyList),
                ("(Map String (List Int32))", NodeKind::EmptyMap),
                ("(Set Char)", NodeKind::EmptySet),
            ] {
                let module: Module = module_with_collection_body(type_name, &format!("(empty {type_name})"));
                assert_eq!(root_kind(&module), kind);
                assert_eq!(root_type_name(&module), type_name);
                assert_eq!(module.find_function("main").unwrap().body().node_refs().len(), 1);
            }
        }

        #[test]
        fn test_empty_needs_a_collection_type() {
            for type_name in ["Float64", "(Option Float64)", "Point"] {
                assert_eq!(
                    collection_error("Float64", &format!("(empty {type_name})")),
                    CheckErrorKind::NotACollectionType(SmolStr::new(type_name))
                );
            }
            assert_eq!(
                collection_error("(List Float64)", "(empty (List Missing))"),
                CheckErrorKind::UnknownType(SmolStr::new("Missing"))
            );
        }

        #[test]
        fn test_type_arguments() {
            let type_argument_count =
                |type_constructor: &str, expected: usize, found: usize| CheckErrorKind::TypeArgumentCount {
                    type_constructor: SmolStr::new(type_constructor),
                    expected,
                    found,
                };
            assert_eq!(
                error_kind("(struct Bag (items List))"),
                type_argument_count("List", 1, 0)
            );
            assert_eq!(
                error_kind("(struct Bag (items (List Int32 Int32)))"),
                type_argument_count("List", 1, 2)
            );
            assert_eq!(
                error_kind("(struct Bag (items (Map Int32)))"),
                type_argument_count("Map", 2, 1)
            );
            assert_eq!(
                error_kind("(struct Bag (items (Vector Int32)))"),
                CheckErrorKind::UnknownType(SmolStr::new("Vector"))
            );
            assert_eq!(
                error_kind("(function main ((items Option)) () ())"),
                type_argument_count("Option", 1, 0)
            );
        }

        #[test]
        fn test_collections_in_type_definitions_and_signatures() {
            let checked: Module = module(
                "(struct Inventory (items (Map String (List Int32))) (tags (Set String)) (best (Option Int32))) \
                 (enum Event (Added (List Int32)) (Removed)) (new-type Names (List String)) \
                 (function main () (Option Inventory) (Option::None Inventory))",
            );
            assert_eq!(checked.defined_type_ids().len(), 3);
            assert_eq!(
                checked
                    .registry()
                    .type_name(checked.find_function("main").unwrap().return_type_id()),
                Some(SmolStr::new("(Option Inventory)"))
            );
        }

        #[test]
        fn test_built_in_type_names_cannot_be_defined() {
            for name in ["List", "Map", "Set", "Option"] {
                for definition in [
                    format!("(struct {name})"),
                    format!("(enum {name} (A))"),
                    format!("(new-type {name} Int32)"),
                ] {
                    assert_eq!(
                        error_kind(&definition),
                        CheckErrorKind::ReservedTypeName(SmolStr::new(name))
                    );
                }
            }
        }

        #[test]
        fn test_list_literals_with_one_and_many_elements() {
            let single: Module = module_with_collection_body("(List Float64)", "(list 1.0f64)");
            assert_eq!(
                root_kind(&single),
                NodeKind::Call {
                    callee: Callee::Collection(CollectionOperation::List)
                }
            );
            assert_eq!(root_type_name(&single), "(List Float64)");
            let many: Module =
                module_with_collection_body("(List (List Float64))", "(list floats floats (list 1.0f64))");
            assert_eq!(root_type_name(&many), "(List (List Float64))");
        }

        #[test]
        fn test_list_literal_errors() {
            assert_eq!(
                collection_error("(List Float64)", "(list)"),
                CheckErrorKind::InvalidOperands {
                    builtin: Builtin::Collection(CollectionOperation::List),
                    requirement: "one or more elements of the same type",
                    found: "no operands".to_owned()
                }
            );
            assert!(matches!(
                collection_error("(List Float64)", "(list 1.0f64 true)"),
                CheckErrorKind::InvalidOperands {
                    builtin: Builtin::Collection(CollectionOperation::List),
                    ..
                }
            ));
            assert_eq!(
                collection_error("(List Int32)", "(list 1.0f64)"),
                mismatch("(List Int32)", "(List Float64)")
            );
        }

        #[test]
        fn test_operations_have_the_types_of_the_design() {
            for (return_type, body) in [
                ("Word64", "(size floats)"),
                ("Word64", "(size names)"),
                ("Word64", "(size letters)"),
                ("(Option Float64)", "(get floats 0u64)"),
                ("(Option Float64)", "(get names \"a\")"),
                ("(Option Float64)", "(first floats)"),
                ("(Option Float64)", "(last floats)"),
                ("(List Float64)", "(append floats 1.0f64)"),
                ("(List Float64)", "(prepend floats 1.0f64)"),
                ("(List Float64)", "(concat floats floats)"),
                ("(Map String Float64)", "(insert names \"a\" 1.0f64)"),
                ("(Set Char)", "(insert letters 'a')"),
                ("(Map String Float64)", "(remove names \"a\")"),
                ("(Set Char)", "(remove letters 'a')"),
                ("Bool", "(contains names \"a\")"),
                ("Bool", "(contains letters 'a')"),
            ] {
                let module: Module = module_with_collection_body(return_type, body);
                assert_eq!(root_type_name(&module), return_type, "{body}");
            }
        }

        #[test]
        fn test_operation_errors_name_the_function_and_the_operands() {
            assert_eq!(
                collection_error("Word64", "(size 1.0f64)"),
                CheckErrorKind::InvalidOperands {
                    builtin: Builtin::Collection(CollectionOperation::Size),
                    requirement: "one `List`, `Map`, or `Set`",
                    found: "`Float64`".to_owned()
                }
            );
            assert!(matches!(
                collection_error("(Option Float64)", "(get floats 0i32)"),
                CheckErrorKind::InvalidOperands {
                    builtin: Builtin::Collection(CollectionOperation::Get),
                    ..
                }
            ));
            assert_eq!(
                collection_error("Float64", "(size floats)"),
                mismatch("Float64", "Word64")
            );
        }

        #[test]
        fn test_some_and_none() {
            let some: Module = module_with_collection_body("(Option Float64)", "(Option::Some 1.0f64)");
            assert!(matches!(
                root_kind(&some),
                NodeKind::ConstructEnum {
                    variant_index: VariantIndex::SOME,
                    ..
                }
            ));
            assert_eq!(root_type_name(&some), "(Option Float64)");
            let none: Module = module_with_collection_body("(Option (List Int32))", "(Option::None (List Int32))");
            assert!(matches!(
                root_kind(&none),
                NodeKind::ConstructEnum {
                    variant_index: VariantIndex::NONE,
                    ..
                }
            ));
            assert_eq!(none.find_function("main").unwrap().body().node_refs().len(), 1);
            let nested: Module =
                module_with_collection_body("(Option (Option Float64))", "(Option::Some (Option::Some 1.0f64))");
            assert_eq!(root_type_name(&nested), "(Option (Option Float64))");
        }

        #[test]
        fn test_some_and_none_errors() {
            assert_eq!(
                collection_error("(Option Float64)", "(Some 1.0f64)"),
                CheckErrorKind::UnknownConstructor(SmolStr::new("Some"))
            );
            assert_eq!(
                collection_error("(Option Float64)", "(Option::Other)"),
                CheckErrorKind::UnknownConstructor(SmolStr::new("Option::Other"))
            );
            assert_eq!(
                collection_error("(Option Float64)", "(Option::Some)"),
                CheckErrorKind::ArgumentCount {
                    callee: SmolStr::new("Option::Some"),
                    expected: 1,
                    found: 0
                }
            );
            assert_eq!(
                collection_error("(Option Float64)", "(Option::Some 1.0f64 2.0f64)"),
                CheckErrorKind::ArgumentCount {
                    callee: SmolStr::new("Option::Some"),
                    expected: 1,
                    found: 2
                }
            );
            assert_eq!(
                collection_error("(Option Float64)", "(Option::Some 1i32)"),
                mismatch("(Option Float64)", "(Option Int32)")
            );
            assert_eq!(
                collection_error("(Option Float64)", "(Option::None Int32)"),
                mismatch("(Option Float64)", "(Option Int32)")
            );
            assert_eq!(
                collection_error("(Option Float64)", "Option::Some"),
                CheckErrorKind::ArgumentCount {
                    callee: SmolStr::new("Option::Some"),
                    expected: 1,
                    found: 0
                }
            );
        }

        #[test]
        fn test_match_on_options() {
            let module: Module = module_with_collection_body(
                "Float64",
                "(match maybe ((Option::Some value) value) (Option::None 0.0f64))",
            );
            let body: &AstBuffer = module.find_function("main").unwrap().body();
            // The scrutinee and one body for each of the two arms.
            assert_eq!(body.root().children().count(), 3);
            module_with_collection_body(
                "Float64",
                "(match maybe (Option::None 0.0f64) ((Option::Some value) value))",
            );
            module_with_collection_body("Float64", "(match maybe (other 0.0f64))");
        }

        #[test]
        fn test_match_on_options_must_be_exhaustive() {
            assert_eq!(
                collection_error("Float64", "(match maybe ((Option::Some value) value))"),
                CheckErrorKind::NonExhaustiveMatch {
                    witness: "Option::None".to_owned()
                }
            );
            assert_eq!(
                collection_error("Float64", "(match maybe (Option::None 0.0f64))"),
                CheckErrorKind::NonExhaustiveMatch {
                    witness: "(Option::Some _)".to_owned()
                }
            );
        }

        #[test]
        fn test_option_patterns_need_an_option() {
            assert_eq!(
                collection_error("Float64", "(match floats (Option::None 0.0f64) (other 1.0f64))"),
                CheckErrorKind::NotAnOption(SmolStr::new("(List Float64)"))
            );
        }

        #[test]
        fn test_map_with_a_function_and_an_operator() {
            let with_function: Module = module_with_collection_body("(List Float64)", "(map square floats)");
            assert_eq!(
                root_kind(&with_function),
                NodeKind::Map {
                    function: FunctionReference::Defined("square".into())
                }
            );
            assert_eq!(root_type_name(&with_function), "(List Float64)");
            let changing_the_type: Module = module_with_collection_body("(List Float64)", "(map length points)");
            assert_eq!(root_type_name(&changing_the_type), "(List Float64)");
            let with_operator: Module = module_with_collection_body("(List Float64)", "(map sqrt floats)");
            assert_eq!(
                root_kind(&with_operator),
                NodeKind::Map {
                    function: FunctionReference::Operator(UnaryOperator::SquareRoot)
                }
            );
        }

        #[test]
        fn test_host_functions_can_be_given_to_map_and_fold() {
            let declarations: &str = "(function-host half ((x Float64)) Float64) \
                 (function-host add ((a Float64) (b Float64)) Float64) \
                 (function-host total ((sum Float64) (key Int32) (value Float64)) Float64)";
            let mapped: Module = module(&format!(
                "{declarations} (function main () (List Float64) (map half (list 1.0f64)))"
            ));
            assert_eq!(
                root_kind(&mapped),
                NodeKind::Map {
                    function: FunctionReference::Host("half".into())
                }
            );
            let folded: Module = module(&format!(
                "{declarations} (function main () Float64 (fold add 0.0f64 (list 1.0f64)))"
            ));
            assert_eq!(
                root_kind(&folded),
                NodeKind::Fold {
                    function: FunctionReference::Host("add".into())
                }
            );
            module(&format!(
                "{declarations} (function main () Float64 \
                 (fold total 0.0f64 (insert (empty (Map Int32 Float64)) 1i32 2.0f64)))"
            ));
        }

        #[test]
        fn test_host_functions_given_to_map_and_fold_are_type_checked() {
            assert_eq!(
                error_kind(
                    "(function-host half ((x Int32)) Float64) \
                     (function main () (List Float64) (map half (list 1.0f64)))"
                ),
                invalid_function("half", "it takes `Int32` but is given `Float64`")
            );
            assert_eq!(
                error_kind(
                    "(function-host add ((a Float64) (b Float64)) Int32) \
                     (function main () Float64 (fold add 0.0f64 (list 1.0f64)))"
                ),
                invalid_function(
                    "add",
                    "it returns `Int32`, but the accumulated value has type `Float64`"
                )
            );
        }

        #[test]
        fn test_host_functions_in_map_and_fold_are_not_call_sites() {
            let declarations: &str = "(function-host half ((x Float64)) Float64) \
                 (function-host add ((a Float64) (b Float64)) Float64) \
                 (function square ((x Float64)) Float64 (* x x))";
            let mapped: String = format!("{declarations} (function main () (List Float64) (map half (list 1.0f64)))");
            assert_eq!(call_sites_of(&mapped, "main").len(), 0);
            let folded: String = format!("{declarations} (function main () Float64 (fold add 0.0f64 (list 1.0f64)))");
            assert_eq!(call_sites_of(&folded, "main").len(), 0);
            let program: String =
                format!("{declarations} (function main () (List Float64) (map square (list 1.0f64)))");
            assert_eq!(call_sites_of(&program, "main").len(), 1);
        }

        #[test]
        fn test_map_errors() {
            assert_eq!(
                collection_error("(List Float64)", "(map square)"),
                CheckErrorKind::ArgumentCount {
                    callee: SmolStr::new("map"),
                    expected: 2,
                    found: 1
                }
            );
            assert_eq!(
                collection_error("(List Float64)", "(map (square 1.0f64) floats)"),
                CheckErrorKind::FunctionNameExpected {
                    higher_order: HigherOrder::Map
                }
            );
            assert_eq!(
                collection_error("(List Float64)", "(map missing floats)"),
                CheckErrorKind::UnknownFunction("missing".into())
            );
            assert_eq!(
                collection_error("(List Float64)", "(map length floats)"),
                invalid_function("length", "it takes `Point` but is given `Float64`")
            );
            assert_eq!(
                collection_error("(List Float64)", "(map add-entry floats)"),
                invalid_function(
                    "add-entry",
                    "it takes `Float64`, `String`, `Float64` but is given `Float64`"
                )
            );
            assert_eq!(
                collection_error("(List Float64)", "(map not floats)"),
                invalid_function("not", "it needs one `Bool` operand, but is given `Float64`")
            );
            assert_eq!(
                collection_error("(List Float64)", "(map size floats)"),
                invalid_function(
                    "size",
                    "only functions of the program and operators such as `+` can be used here"
                )
            );
            assert!(matches!(
                collection_error("(List Float64)", "(map square letters)"),
                CheckErrorKind::InvalidOperands {
                    builtin: Builtin::HigherOrder(HigherOrder::Map),
                    ..
                }
            ));
            assert_eq!(
                collection_error("(List Float64)", "(map square (list 1i32))"),
                invalid_function("square", "it takes `Float64` but is given `Int32`")
            );
        }

        #[test]
        fn test_operators_must_have_as_many_operands_as_the_function_is_given() {
            assert_eq!(
                collection_error("(List Float64)", "(map + floats)"),
                invalid_function(
                    "+",
                    "it needs two operands of the same numeric type, but is given `Float64`"
                )
            );
            assert_eq!(
                collection_error("Float64", "(fold sqrt 0.0f64 floats)"),
                invalid_function(
                    "sqrt",
                    "it needs one `Float32` or `Float64` operand, but is given `Float64`, `Float64`"
                )
            );
        }

        #[test]
        fn test_fold_over_every_kind_of_collection() {
            let list: Module = module_with_collection_body("Float64", "(fold + 0.0f64 floats)");
            assert_eq!(
                root_kind(&list),
                NodeKind::Fold {
                    function: FunctionReference::Operator(BinaryOperator::Add)
                }
            );
            let nested: Module = module_with_collection_body("Float64", "(fold + 0.0f64 (map square floats))");
            assert_eq!(root_type_name(&nested), "Float64");
            module_with_collection_body("Word64", "(fold + 0u64 (list 1u64 2u64))");
            module_with_collection_body("Float64", "(fold add-entry 0.0f64 names)");
            let counting_characters: String = collection_source("Word64", "(fold count-letter 0u64 letters)").replace(
                "(function main",
                "(function count-letter ((total Word64) (letter Char)) Word64 (+ total 1u64)) (function main",
            );
            module(&counting_characters);
        }

        #[test]
        fn test_errors_in_the_operands_of_map_and_fold_are_reported() {
            let unknown: CheckErrorKind = CheckErrorKind::UnknownVariable("missing".into());
            assert_eq!(collection_error("(List Float64)", "(map square missing)"), unknown);
            assert_eq!(collection_error("Float64", "(fold + 0.0f64 missing)"), unknown);
            assert_eq!(collection_error("Float64", "(fold + missing floats)"), unknown);
        }

        #[test]
        fn test_fold_errors() {
            assert_eq!(
                collection_error("Float64", "(fold + 0.0f64)"),
                CheckErrorKind::ArgumentCount {
                    callee: SmolStr::new("fold"),
                    expected: 3,
                    found: 2
                }
            );
            assert_eq!(
                collection_error("Float64", "(fold 1i32 0.0f64 floats)"),
                CheckErrorKind::FunctionNameExpected {
                    higher_order: HigherOrder::Fold
                }
            );
            assert_eq!(
                collection_error("Float64", "(fold + 0.0f64 maybe)"),
                CheckErrorKind::InvalidOperands {
                    builtin: Builtin::HigherOrder(HigherOrder::Fold),
                    requirement: "a function, an initial value, and a `List`, `Set`, or `Map`",
                    found: "`(Option Float64)`".to_owned()
                }
            );
            assert_eq!(
                collection_error("Float64", "(fold + 0i32 floats)"),
                invalid_function(
                    "+",
                    "it needs two operands of the same numeric type, but is given `Int32`, `Float64`"
                )
            );
            assert_eq!(
                collection_error("Float64", "(fold < 0.0f64 floats)"),
                invalid_function("<", "it returns `Bool`, but the accumulated value has type `Float64`")
            );
            assert_eq!(
                collection_error("Float64", "(fold add-entry 0.0f64 floats)"),
                invalid_function(
                    "add-entry",
                    "it takes `Float64`, `String`, `Float64` but is given `Float64`, `Float64`"
                )
            );
            assert_eq!(
                collection_error("Float64", "(fold square 0.0f64 names)"),
                invalid_function(
                    "square",
                    "it takes `Float64` but is given `Float64`, `String`, `Float64`"
                )
            );
        }

        #[test]
        fn test_calls_through_map_and_fold_count_for_cycles() {
            let cycle = |text: &str| CheckErrorKind::CallCycle { cycle: text.to_owned() };
            assert_eq!(
                error_kind(
                    "(function again ((item Int32)) Int32 \
                       (match (first (map again (list item))) ((Option::Some value) value) (Option::None 0i32)))"
                ),
                cycle("`again` -> `again`")
            );
            assert_eq!(
                error_kind(
                    "(function total ((accumulator Int32) (item Int32)) Int32 \
                       (fold total accumulator (list item))) \
                     (function main () Int32 (total 0i32 1i32))"
                ),
                cycle("`total` -> `total`")
            );
            assert_eq!(
                error_kind(
                    "(function ping ((x Int32)) Int32 (fold pong x (list x))) \
                     (function pong ((a Int32) (b Int32)) Int32 (ping a))"
                ),
                cycle("`ping` -> `pong` -> `ping`")
            );
            // Operators do not call functions of the program.
            check_source("(function main ((items (List Int32))) Int32 (fold + 0i32 items))").unwrap();
        }

        #[test]
        fn test_collection_type_details_are_registered_once() {
            let module: Module = module_with_collection_body("(List Float64)", "(append floats 1.0f64)");
            let list_type_id: TypeId = module.find_function("main").unwrap().return_type_id();
            assert_eq!(
                module.registry().get_kind(list_type_id).as_deref(),
                Some(&TypeKind::List(TypeId::F64))
            );
            assert_eq!(
                module.find_function("main").unwrap().parameters()[0].type_id(),
                list_type_id
            );
        }
    }
}

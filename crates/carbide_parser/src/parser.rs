//! Interpretation of S-expressions as definitions, expressions, and patterns.

use crate::error::ExpectedForm;
use crate::error::FormUsage;
use crate::error::ParseError;
use crate::form::Form;
use crate::form::FormForest;
use crate::form::FormKind;
use crate::form::FormList;
use crate::lexer::Atom;
use crate::lexer::FieldChain;
use crate::span::Spanned;
use crate::symbol::NameOrConstructor;
use crate::symbol::Symbol;
use crate::syntax::CalleeName;
use crate::syntax::ConstructorName;
use crate::syntax::Definition;
use crate::syntax::DefinitionTree;
use crate::syntax::EnumDeclaration;
use crate::syntax::Expression;
use crate::syntax::ExpressionKind;
use crate::syntax::FieldDeclaration;
use crate::syntax::FunctionDeclaration;
use crate::syntax::LetBinding;
use crate::syntax::MatchArm;
use crate::syntax::NewTypeDeclaration;
use crate::syntax::Parameter;
use crate::syntax::Pattern;
use crate::syntax::PatternKind;
use crate::syntax::StructDeclaration;
use crate::syntax::TypeExpression;
use crate::syntax::VariantDeclaration;
use crate::tree::Expansion;
use carbide_ast::VariableName;
use carbide_tree::NodeLimit;
use carbide_types::FieldName;
use carbide_types::FunctionName;
use carbide_types::Keyword;
use carbide_types::NewTypeName;
use carbide_types::SourcePosition;
use carbide_types::Span;
use carbide_types::StructName;
use carbide_types::TypeName;
use carbide_types::VariantName;
use carbide_types::{EnumName, FoldKind, LiteralValue, OptionVariant, SpecialForm};

impl DefinitionTree {
    /// Parses a whole source text, stopping at the first error. Source text may nest as deeply as memory allows.
    ///
    /// # Errors
    ///
    /// If `source` is not well-formed, or needs more nodes than `NodeLimit::MAXIMUM`.
    pub fn parse(source: &str) -> Result<Self, ParseError> {
        Self::parse_within(source, NodeLimit::MAXIMUM)
    }

    /// Like `parse`, but fails once there are more nodes than `limit` allows. The limit applies to all the forms of the
    /// source together, and again to each expression and pattern.
    ///
    /// # Errors
    ///
    /// If `source` is not well-formed, or needs more nodes than `limit` allows.
    pub fn parse_within(source: &str, limit: NodeLimit) -> Result<Self, ParseError> {
        let forest: FormForest = FormForest::read_within(source, limit)?;
        let definitions: Vec<Spanned<Definition>> = forest
            .roots()
            .into_iter()
            .map(Definition::parse)
            .collect::<Result<_, _>>()?;
        Ok(Self::new(definitions))
    }
}

impl Definition {
    fn parse(form: Form<'_>) -> Result<Spanned<Self>, ParseError> {
        let Some((head, operands)): Option<(Form<'_>, FormList<'_>)> = form.split_head() else {
            return Err(form.unexpected(ExpectedForm::Definition));
        };
        let definition: Self = match head.keyword() {
            Some(Keyword::NewType) => Self::NewType(NewTypeDeclaration::parse(form, &operands)?),
            Some(Keyword::Struct) => Self::Struct(StructDeclaration::parse(form, &operands)?),
            Some(Keyword::Enum) => Self::Enum(EnumDeclaration::parse(form, &operands)?),
            Some(Keyword::Function) => Self::Function(FunctionDeclaration::parse(form, &operands)?),
            Some(Keyword::FunctionHost | Keyword::Let | Keyword::If | Keyword::Match) | None => {
                return Err(head.unexpected(ExpectedForm::Definition))
            }
        };
        Ok(Spanned::new(definition, form.span()))
    }
}

impl NewTypeDeclaration {
    fn parse(form: Form<'_>, operands: &[Form<'_>]) -> Result<Self, ParseError> {
        let [name, wrapped_type]: &[Form<'_>] = operands else {
            return Err(form.malformed(FormUsage::NewType));
        };
        let name: Spanned<NewTypeName> = name.name(ExpectedForm::NewTypeName)?;
        Ok(Self::new(name, TypeExpression::parse(*wrapped_type)?))
    }
}

impl StructDeclaration {
    fn parse(form: Form<'_>, operands: &[Form<'_>]) -> Result<Self, ParseError> {
        let Some((name, fields)): Option<(&Form<'_>, &[Form<'_>])> = operands.split_first() else {
            return Err(form.malformed(FormUsage::Struct));
        };
        let name: Spanned<StructName> = name.name(ExpectedForm::StructName)?;
        let fields: Vec<Spanned<FieldDeclaration>> = fields
            .iter()
            .copied()
            .map(FieldDeclaration::parse)
            .collect::<Result<_, _>>()?;
        Ok(Self::new(name, fields))
    }
}

impl FieldDeclaration {
    fn parse(form: Form<'_>) -> Result<Spanned<Self>, ParseError> {
        let [name, declared_type]: [Form<'_>; 2] = form.list_of(FormUsage::Field)?;
        let name: Spanned<FieldName> = name.name(ExpectedForm::FieldName)?;
        Ok(Spanned::new(
            Self::new(name, TypeExpression::parse(declared_type)?),
            form.span(),
        ))
    }
}

impl EnumDeclaration {
    fn parse(form: Form<'_>, operands: &[Form<'_>]) -> Result<Self, ParseError> {
        let Some((name, variants)): Option<(&Form<'_>, &[Form<'_>])> = operands.split_first() else {
            return Err(form.malformed(FormUsage::Enum));
        };
        let name: Spanned<EnumName> = name.name(ExpectedForm::EnumName)?;
        let variants: Vec<Spanned<VariantDeclaration>> = variants
            .iter()
            .copied()
            .map(VariantDeclaration::parse)
            .collect::<Result<_, _>>()?;
        Ok(Self::new(name, variants))
    }
}

impl VariantDeclaration {
    fn parse(form: Form<'_>) -> Result<Spanned<Self>, ParseError> {
        let Some((name, payload_types)): Option<(Form<'_>, FormList<'_>)> = form.split_head() else {
            return Err(form.malformed(FormUsage::Variant));
        };
        let name: Spanned<VariantName> = name.name(ExpectedForm::VariantName)?;
        let payload_types: Vec<TypeExpression> = payload_types
            .into_iter()
            .map(TypeExpression::parse)
            .collect::<Result<_, _>>()?;
        Ok(Spanned::new(Self::new(name, payload_types), form.span()))
    }
}

impl FunctionDeclaration {
    fn parse(form: Form<'_>, operands: &[Form<'_>]) -> Result<Self, ParseError> {
        let [name, parameters, return_type, body]: &[Form<'_>] = operands else {
            return Err(form.malformed(FormUsage::Function));
        };
        let name: Spanned<FunctionName> = name.name(ExpectedForm::FunctionName)?;
        let parameters: Vec<Spanned<Parameter>> = parameters
            .list_items(FormUsage::Function)?
            .into_iter()
            .map(Parameter::parse)
            .collect::<Result<_, _>>()?;
        let return_type: TypeExpression = TypeExpression::parse(*return_type)?;
        Ok(Self::new(name, parameters, return_type, Expression::parse(*body)?))
    }
}

impl Parameter {
    fn parse(form: Form<'_>) -> Result<Spanned<Self>, ParseError> {
        let [name, declared_type]: [Form<'_>; 2] = form.list_of(FormUsage::Parameter)?;
        let name: Spanned<VariableName> = name.name(ExpectedForm::ParameterName)?;
        Ok(Spanned::new(
            Self::new(name, TypeExpression::parse(declared_type)?),
            form.span(),
        ))
    }
}

impl TypeExpression {
    fn parse(form: Form<'_>) -> Result<Self, ParseError> {
        Self::build(form, Self::expand_type)
    }

    /// Interprets one form as a type, without looking inside the forms that become its arguments.
    fn expand_type<'forms>(form: Form<'forms>) -> Result<Expansion<'forms, TypeName>, ParseError> {
        if !matches!(form.kind(), FormKind::List) {
            let name: Spanned<TypeName> = form.name(ExpectedForm::TypeName)?;
            return Ok(Expansion::leaf(name.into_item(), form.span()));
        }
        let Some((head, arguments)): Option<(Form<'forms>, FormList<'forms>)> = form.split_head() else {
            return Err(form.unexpected(ExpectedForm::TypeName));
        };
        let constructor: Spanned<TypeName> = head.name(ExpectedForm::TypeConstructorName)?;
        if arguments.is_empty() {
            return Err(form.malformed(FormUsage::AppliedType));
        }
        Ok(Expansion::new(constructor.into_item(), form.span(), arguments))
    }
}

impl Expression {
    fn parse(form: Form<'_>) -> Result<Self, ParseError> {
        Self::build(form, ExpressionKind::expand)
    }
}

impl ExpressionKind {
    /// Interprets one form as an expression, without looking inside the forms that become its children.
    fn expand<'forms>(form: Form<'forms>) -> Result<Expansion<'forms, Self>, ParseError> {
        match form.kind() {
            FormKind::Atom(Atom::Literal(literal)) => Ok(Expansion::leaf(Self::Literal(literal.clone()), form.span())),
            FormKind::Atom(Atom::FieldAccess { instance, fields }) => Self::expand_field_access(instance, fields),
            FormKind::Atom(Atom::Symbol(symbol)) => {
                let symbol: Spanned<Symbol> = Spanned::new(symbol.clone(), form.span());
                let kind: Self = match symbol.name_or_constructor::<VariableName>()? {
                    NameOrConstructor::Name(name) => Self::Variable(name.into_item()),
                    NameOrConstructor::Constructor(constructor) => match constructor.item().option_variant() {
                        // Neither variant of `Option` can be written without what follows it.
                        Some(OptionVariant::Some) => return Err(form.malformed(FormUsage::OptionSome)),
                        Some(OptionVariant::None) => return Err(form.malformed(FormUsage::OptionNone)),
                        None => Self::Construct { constructor },
                    },
                };
                Ok(Expansion::leaf(kind, form.span()))
            }
            FormKind::List => match form.split_head() {
                None => Ok(Expansion::leaf(Self::Literal(LiteralValue::Void), form.span())),
                Some((head, operands)) => Self::expand_list(form, head, operands),
            },
        }
    }

    /// `a.b.c` is the variable `a`, wrapped in an access of `b`, wrapped in an access of `c`.
    fn expand_field_access<'forms>(
        instance: &Spanned<Symbol>,
        fields: &FieldChain,
    ) -> Result<Expansion<'forms, Self>, ParseError> {
        let instance: Spanned<VariableName> = instance.clone().unqualified_name()?;
        let instance_span: Span = instance.span();
        let start: SourcePosition = instance_span.start();
        let mut expansion: Expansion<'forms, Self> =
            Expansion::leaf(Self::Variable(instance.into_item()), instance_span);
        for field in fields.iter() {
            let field: Spanned<FieldName> = field.clone().unqualified_name()?;
            let span: Span = Span::new(start, field.span().end());
            expansion.wrap(Spanned::new(Self::FieldAccess { field }, span));
        }
        Ok(expansion)
    }

    fn expand_list<'forms>(
        form: Form<'forms>,
        head: Form<'forms>,
        operands: FormList<'forms>,
    ) -> Result<Expansion<'forms, Self>, ParseError> {
        match head.keyword() {
            Some(Keyword::Let) => Self::expand_let(form, &operands),
            Some(Keyword::If) => Self::expand_if(form, operands),
            Some(Keyword::Match) => Self::expand_match(form, &operands),
            Some(Keyword::NewType | Keyword::Struct | Keyword::Enum | Keyword::Function | Keyword::FunctionHost)
            | None => Self::expand_application(form, head, operands),
        }
    }

    fn expand_application<'forms>(
        form: Form<'forms>,
        head: Form<'forms>,
        operands: FormList<'forms>,
    ) -> Result<Expansion<'forms, Self>, ParseError> {
        let symbol: Spanned<Symbol> = head.symbol(ExpectedForm::FunctionOrConstructor)?;
        if let Some(special_form) = symbol.item().special_form() {
            return match special_form {
                SpecialForm::List => Self::expand_list_literal(form, operands),
                SpecialForm::Empty => Self::expand_empty(form, &operands),
                SpecialForm::ListMap => Self::expand_map(form, &operands),
                SpecialForm::ListFold => Self::expand_fold(form, FoldKind::List, &operands),
                SpecialForm::SetFold => Self::expand_fold(form, FoldKind::Set, &operands),
                SpecialForm::MapFold => Self::expand_fold(form, FoldKind::Map, &operands),
            };
        }
        let kind: Self = match symbol.callee_or_constructor()? {
            NameOrConstructor::Name(function) => Self::Call { function },
            NameOrConstructor::Constructor(constructor) => match constructor.item().option_variant() {
                Some(OptionVariant::Some) => return Self::expand_some(form, operands),
                Some(OptionVariant::None) => return Self::expand_none(form, &operands),
                None => Self::Construct { constructor },
            },
        };
        Ok(Expansion::new(kind, form.span(), operands))
    }

    fn expand_list_literal<'forms>(
        form: Form<'forms>,
        elements: FormList<'forms>,
    ) -> Result<Expansion<'forms, Self>, ParseError> {
        if elements.is_empty() {
            return Err(form.malformed(FormUsage::List));
        }
        Ok(Expansion::new(Self::List, form.span(), elements))
    }

    fn expand_empty<'forms>(
        form: Form<'forms>,
        operands: &[Form<'forms>],
    ) -> Result<Expansion<'forms, Self>, ParseError> {
        let [collection_type]: &[Form<'forms>] = operands else {
            return Err(form.malformed(FormUsage::Empty));
        };
        let collection_type: TypeExpression = TypeExpression::parse(*collection_type)?;
        Ok(Expansion::leaf(Self::Empty { collection_type }, form.span()))
    }

    fn expand_some<'forms>(
        form: Form<'forms>,
        operands: FormList<'forms>,
    ) -> Result<Expansion<'forms, Self>, ParseError> {
        let [_value]: &[Form<'forms>] = operands.as_slice() else {
            return Err(form.malformed(FormUsage::OptionSome));
        };
        Ok(Expansion::new(Self::OptionSome, form.span(), operands))
    }

    fn expand_none<'forms>(
        form: Form<'forms>,
        operands: &[Form<'forms>],
    ) -> Result<Expansion<'forms, Self>, ParseError> {
        let [element_type]: &[Form<'forms>] = operands else {
            return Err(form.malformed(FormUsage::OptionNone));
        };
        let element_type: TypeExpression = TypeExpression::parse(*element_type)?;
        Ok(Expansion::leaf(Self::OptionNone { element_type }, form.span()))
    }

    fn expand_map<'forms>(
        form: Form<'forms>,
        operands: &[Form<'forms>],
    ) -> Result<Expansion<'forms, Self>, ParseError> {
        let [function, list]: &[Form<'forms>] = operands else {
            return Err(form.malformed(FormUsage::Map));
        };
        let function: Spanned<CalleeName> = function.callee_name()?;
        let mut children: FormList<'forms> = FormList::new();
        children.push(*list);
        Ok(Expansion::new(Self::Map { function }, form.span(), children))
    }

    fn expand_fold<'forms>(
        form: Form<'forms>,
        kind: FoldKind,
        operands: &[Form<'forms>],
    ) -> Result<Expansion<'forms, Self>, ParseError> {
        let [function, initial, collection]: &[Form<'forms>] = operands else {
            return Err(form.malformed(FormUsage::Fold(kind)));
        };
        let function: Spanned<CalleeName> = function.callee_name()?;
        let mut children: FormList<'forms> = FormList::new();
        children.extend([*initial, *collection]);
        Ok(Expansion::new(Self::Fold { kind, function }, form.span(), children))
    }

    fn expand_let<'forms>(
        form: Form<'forms>,
        operands: &[Form<'forms>],
    ) -> Result<Expansion<'forms, Self>, ParseError> {
        let [bindings, body]: &[Form<'forms>] = operands else {
            return Err(form.malformed(FormUsage::Let));
        };
        let mut let_bindings: Vec<Spanned<LetBinding>> = Vec::new();
        let mut children: FormList<'forms> = FormList::new();
        for binding in bindings.list_items(FormUsage::Let)? {
            let [name, value]: [Form<'forms>; 2] = binding.list_of(FormUsage::Binding)?;
            let_bindings.push(Spanned::new(
                LetBinding::new(name.name(ExpectedForm::VariableName)?),
                binding.span(),
            ));
            children.push(value);
        }
        children.push(*body);
        Ok(Expansion::new(
            Self::Let { bindings: let_bindings },
            form.span(),
            children,
        ))
    }

    fn expand_if<'forms>(
        form: Form<'forms>,
        operands: FormList<'forms>,
    ) -> Result<Expansion<'forms, Self>, ParseError> {
        let [_condition, _consequent, _alternative]: &[Form<'forms>] = operands.as_slice() else {
            return Err(form.malformed(FormUsage::If));
        };
        Ok(Expansion::new(Self::If, form.span(), operands))
    }

    fn expand_match<'forms>(
        form: Form<'forms>,
        operands: &[Form<'forms>],
    ) -> Result<Expansion<'forms, Self>, ParseError> {
        let Some((scrutinee, arms)): Option<(&Form<'forms>, &[Form<'forms>])> = operands.split_first() else {
            return Err(form.malformed(FormUsage::Match));
        };
        let mut match_arms: Vec<Spanned<MatchArm>> = Vec::new();
        let mut children: FormList<'forms> = FormList::new();
        children.push(*scrutinee);
        for arm in arms {
            let [pattern, body]: [Form<'forms>; 2] = arm.list_of(FormUsage::Arm)?;
            match_arms.push(Spanned::new(MatchArm::new(Pattern::parse(pattern)?), arm.span()));
            children.push(body);
        }
        Ok(Expansion::new(Self::Match { arms: match_arms }, form.span(), children))
    }
}

impl Pattern {
    fn parse(form: Form<'_>) -> Result<Self, ParseError> {
        Self::build(form, PatternKind::expand)
    }
}

impl PatternKind {
    fn expand<'forms>(form: Form<'forms>) -> Result<Expansion<'forms, Self>, ParseError> {
        match form.kind() {
            FormKind::Atom(Atom::Literal(_) | Atom::FieldAccess { .. }) => Err(form.unexpected(ExpectedForm::Pattern)),
            FormKind::Atom(Atom::Symbol(symbol)) => {
                let symbol: Spanned<Symbol> = Spanned::new(symbol.clone(), form.span());
                let kind: Self = match symbol.name_or_constructor::<VariableName>()? {
                    NameOrConstructor::Name(name) => Self::Binding(name.into_item()),
                    NameOrConstructor::Constructor(constructor) => Self::Constructor { constructor },
                };
                Ok(Expansion::leaf(kind, form.span()))
            }
            FormKind::List => {
                let Some((constructor, fields)): Option<(Form<'forms>, FormList<'forms>)> = form.split_head() else {
                    return Err(form.unexpected(ExpectedForm::Pattern));
                };
                let constructor: Spanned<ConstructorName> =
                    constructor.symbol(ExpectedForm::ConstructorName)?.constructor_name()?;
                Ok(Expansion::new(Self::Constructor { constructor }, form.span(), fields))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::error::ExpectedForm;
    use crate::error::FormDescription;
    use crate::error::FormUsage;
    use crate::error::ParseError;
    use crate::error::ParseErrorKind;
    use crate::span::Spanned;
    use crate::syntax::Definition;
    use crate::syntax::DefinitionTree;
    use crate::syntax::EnumDeclaration;
    use crate::syntax::Expression;
    use crate::syntax::ExpressionKind;
    use crate::syntax::ExpressionNode;
    use crate::syntax::FieldDeclaration;
    use crate::syntax::FunctionDeclaration;
    use crate::syntax::NewTypeDeclaration;
    use crate::syntax::PatternKind;
    use crate::syntax::PatternNode;
    use crate::syntax::QualifiedVariant;
    use crate::syntax::StructDeclaration;
    use crate::syntax::TypeExpression;
    use crate::syntax::TypeExpressionNode;
    use crate::syntax::VariantDeclaration;
    use carbide_ast::VariableName;
    use carbide_tree::NodeLimit;
    use carbide_types::FoldKind;
    use carbide_types::FunctionName;
    use carbide_types::NameError;
    use carbide_types::NewTypeName;
    use carbide_types::SourcePosition;
    use carbide_types::Span;
    use carbide_types::StructName;
    use carbide_types::TypeName;
    use carbide_types::VariantName;
    use carbide_types::{EnumName, LiteralValue};
    use std::iter::once;

    /// Takes apart a value that a test knows to have a particular shape.
    macro_rules! expect_shape {
        ($value:expr, $pattern:pat => $bound:expr) => {
            match $value {
                $pattern => $bound,
                other => panic!("unexpected shape: {other:?}"),
            }
        };
    }

    impl Definition {
        fn only_one_in(source: &str) -> Self {
            let tree: DefinitionTree = DefinitionTree::parse(source).unwrap();
            expect_shape!(tree.definitions(), [only] => only.item().clone())
        }
    }

    impl FunctionDeclaration {
        fn only_one_in(source: &str) -> Self {
            expect_shape!(Definition::only_one_in(source), Definition::Function(function) => function)
        }
    }

    impl StructDeclaration {
        fn only_one_in(source: &str) -> Self {
            expect_shape!(Definition::only_one_in(source), Definition::Struct(declaration) => declaration)
        }
    }

    impl EnumDeclaration {
        fn only_one_in(source: &str) -> Self {
            expect_shape!(Definition::only_one_in(source), Definition::Enum(declaration) => declaration)
        }
    }

    impl Expression {
        fn of_body(body: &str) -> Self {
            FunctionDeclaration::only_one_in(&format!("(function main () Int32 {body})"))
                .body()
                .clone()
        }

        fn shown(body: &str) -> String {
            Self::of_body(body).root().show()
        }
    }

    /// Writes S-expressions.
    struct SExpression;

    impl SExpression {
        fn list(head: &str, items: &[String]) -> String {
            let words: Vec<&str> = once(head).chain(items.iter().map(String::as_str)).collect();
            format!("({})", words.join(" "))
        }
    }

    impl ExpressionNode<'_> {
        /// An expression or pattern written out as an S-expression, which shows its shape at a glance.
        fn show(self) -> String {
            let children: Vec<String> = self.children().map(ExpressionNode::show).collect();
            match self.kind() {
                ExpressionKind::Literal(literal) => format!("{literal:?}"),
                ExpressionKind::Variable(name) => name.as_str().to_string(),
                ExpressionKind::FieldAccess { field } => format!("(. {} {})", children[0], field.item().as_str()),
                ExpressionKind::Call { function } => SExpression::list(&function.item().to_string(), &children),
                ExpressionKind::Construct { constructor } => {
                    SExpression::list(&constructor.item().to_string(), &children)
                }
                ExpressionKind::Let { bindings } => {
                    let written: Vec<String> = bindings
                        .iter()
                        .zip(&children)
                        .map(|(binding, value)| format!("({} {value})", binding.item().name().item().as_str()))
                        .collect();
                    format!("(let ({}) {})", written.join(" "), children.last().unwrap())
                }
                ExpressionKind::If => SExpression::list("if", &children),
                ExpressionKind::List => SExpression::list("list", &children),
                ExpressionKind::Empty { collection_type } => {
                    SExpression::list("empty", &[collection_type.root().show()])
                }
                ExpressionKind::OptionSome => SExpression::list("Option::Some", &children),
                ExpressionKind::OptionNone { element_type } => {
                    SExpression::list("Option::None", &[element_type.root().show()])
                }
                ExpressionKind::Map { function } => {
                    SExpression::list("List::map", &[vec![function.item().to_string()], children].concat())
                }
                ExpressionKind::Fold { kind, function } => {
                    let form: String = kind.form().to_string();
                    SExpression::list(&form, &[vec![function.item().to_string()], children].concat())
                }
                ExpressionKind::Match { arms } => {
                    let written: Vec<String> = arms
                        .iter()
                        .zip(&children[1..])
                        .map(|(arm, body)| format!("({} {body})", arm.item().pattern().root().show()))
                        .collect();
                    SExpression::list("match", &[vec![children[0].clone()], written].concat())
                }
            }
        }
    }

    impl TypeExpressionNode<'_> {
        fn show(self) -> String {
            let arguments: Vec<String> = self.children().map(TypeExpressionNode::show).collect();
            if arguments.is_empty() {
                self.kind().to_string()
            } else {
                SExpression::list(&self.kind().to_string(), &arguments)
            }
        }
    }

    impl PatternNode<'_> {
        fn show(self) -> String {
            let fields: Vec<String> = self.children().map(PatternNode::show).collect();
            match self.kind() {
                PatternKind::Binding(name) => name.as_str().to_string(),
                PatternKind::Constructor { constructor } => SExpression::list(&constructor.item().to_string(), &fields),
            }
        }
    }

    impl ParseErrorKind {
        /// The error for `A::B` where an unqualified name is required.
        fn qualified_a_b() -> Self {
            let enum_name: EnumName = EnumName::new("A").unwrap();
            Self::QualifiedName(QualifiedVariant::new(enum_name, VariantName::new("B").unwrap()))
        }
    }

    impl ParseError {
        fn assert_in(source: &str, kind: &ParseErrorKind, column: u32) {
            let error: ParseError = DefinitionTree::parse(source).unwrap_err();
            assert_eq!(error.kind(), kind, "{source}");
            assert_eq!(error.span().start(), SourcePosition::new(1, column), "{source}");
        }

        fn assert_malformed_in(source: &str, usage: FormUsage, column: u32) {
            Self::assert_in(source, &ParseErrorKind::MalformedForm { usage }, column);
        }

        fn assert_expected_in(source: &str, expected: ExpectedForm, found: FormDescription, column: u32) {
            Self::assert_in(source, &ParseErrorKind::Expected { expected, found }, column);
        }
    }

    #[test]
    fn test_node_limit_applies_to_expressions_after_expansion() {
        // The forms are `function`, `f`, `()`, `Int32`, `x.a.b.c.d.e.f.g`, and the list: six nodes. The access
        // expands into eight.
        let source: &str = "(function f () Int32 x.a.b.c.d.e.f.g)";
        assert!(DefinitionTree::parse_within(source, NodeLimit::new(8)).is_ok());
        let error: ParseError = DefinitionTree::parse_within(source, NodeLimit::new(7)).unwrap_err();
        assert_eq!(error.kind(), &ParseErrorKind::TooManyNodes);
        assert_eq!(error.span().start(), SourcePosition::new(1, 22));
    }

    #[test]
    fn test_empty_input() {
        assert_eq!(DefinitionTree::parse(""), Ok(DefinitionTree::default()));
        assert_eq!(
            DefinitionTree::parse("  # nothing here\n"),
            Ok(DefinitionTree::default())
        );
    }

    #[test]
    fn test_multiple_definitions_keep_order_and_spans() {
        let tree: DefinitionTree = DefinitionTree::parse("(struct A)\n(enum B)\n(function c () Void ())").unwrap();
        let (first, second, third): (&Spanned<Definition>, &Spanned<Definition>, &Spanned<Definition>) =
            expect_shape!(tree.definitions(), [first, second, third] => (first, second, third));
        assert!(matches!(first.item(), Definition::Struct(_)));
        assert!(matches!(second.item(), Definition::Enum(_)));
        assert!(matches!(third.item(), Definition::Function(_)));
        let expected: Span = Span::new(SourcePosition::new(2, 1), SourcePosition::new(2, 9));
        assert_eq!(second.span(), expected);
    }

    #[test]
    fn test_new_types() {
        for (source, expected) in [
            ("(new-type Uuid String)", TypeName::new("String").unwrap()),
            ("(new-type UserId Uuid)", TypeName::new("Uuid").unwrap()),
            ("(new-type Nothing Void)", TypeName::new("Void").unwrap()),
        ] {
            let declaration: NewTypeDeclaration =
                expect_shape!(Definition::only_one_in(source), Definition::NewType(declaration) => declaration);
            assert_eq!(declaration.wrapped_type().root().kind(), &expected);
        }
        let declaration: Definition = Definition::only_one_in("(new-type Uuid String)");
        let name: NewTypeName =
            expect_shape!(declaration, Definition::NewType(declaration) => declaration.name().item().clone());
        assert_eq!(name, NewTypeName::new("Uuid").unwrap());
    }

    #[test]
    fn test_malformed_new_types() {
        ParseError::assert_malformed_in("(new-type)", FormUsage::NewType, 1);
        ParseError::assert_malformed_in("(new-type A)", FormUsage::NewType, 1);
        ParseError::assert_malformed_in("(new-type A Int32 Int32)", FormUsage::NewType, 1);
        ParseError::assert_expected_in(
            "(new-type 1i32 Int32)",
            ExpectedForm::NewTypeName,
            FormDescription::Literal,
            11,
        );
        let lowercase_constructor: ParseErrorKind = ParseErrorKind::Name(NameError::NotCapitalized("value".into()));
        ParseError::assert_in("(new-type A (value Int32))", &lowercase_constructor, 14);
        let lowercase: ParseErrorKind = ParseErrorKind::Name(NameError::NotCapitalized("a".into()));
        ParseError::assert_in("(new-type a Int32)", &lowercase, 11);
        let keyword: ParseErrorKind = ParseErrorKind::Name(NameError::NotCapitalized("new-type".into()));
        ParseError::assert_in("(struct new-type)", &keyword, 9);
    }

    #[test]
    fn test_struct_name() {
        assert_eq!(
            StructDeclaration::only_one_in("(struct Empty)").name().item(),
            &StructName::new("Empty").unwrap()
        );
    }

    #[test]
    fn test_struct_fields() {
        for (source, expected) in [
            ("(struct Empty)", Vec::new()),
            (
                "(struct Label (text String))",
                vec![("text", TypeName::new("String").unwrap())],
            ),
            (
                "(struct P (x Float64) (y Void))",
                vec![
                    ("x", TypeName::new("Float64").unwrap()),
                    ("y", TypeName::new("Void").unwrap()),
                ],
            ),
        ] {
            let declaration: StructDeclaration = StructDeclaration::only_one_in(source);
            let actual: Vec<(&str, TypeName)> = declaration
                .fields()
                .iter()
                .map(|field: &Spanned<FieldDeclaration>| {
                    let field: &FieldDeclaration = field.item();
                    (
                        field.name().item().as_str(),
                        field.declared_type().root().kind().clone(),
                    )
                })
                .collect();
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn test_enum_variants() {
        assert_eq!(EnumDeclaration::only_one_in("(enum Never)").variants().len(), 0);
        assert_eq!(EnumDeclaration::only_one_in("(enum One (Only))").variants().len(), 1);
        let declaration: EnumDeclaration =
            EnumDeclaration::only_one_in("(enum Shape (Circle Float64) (Rectangle Float64 Float64) (Point))");
        assert_eq!(declaration.name().item(), &EnumName::new("Shape").unwrap());
        let variants: Vec<(&str, usize)> = declaration
            .variants()
            .iter()
            .map(|variant: &Spanned<VariantDeclaration>| {
                let variant: &VariantDeclaration = variant.item();
                (variant.name().item().as_str(), variant.payload_types().len())
            })
            .collect();
        assert_eq!(variants, vec![("Circle", 1), ("Rectangle", 2), ("Point", 0)]);
        assert_eq!(
            declaration.variants()[0].item().payload_types()[0].root().kind(),
            &TypeName::new("Float64").unwrap()
        );
    }

    #[test]
    fn test_function_parameters() {
        assert_eq!(
            FunctionDeclaration::only_one_in("(function f () Int32 1i32)")
                .parameters()
                .len(),
            0
        );
        assert_eq!(
            FunctionDeclaration::only_one_in("(function f ((a Int32)) Int32 a)")
                .parameters()
                .len(),
            1
        );
        let function: FunctionDeclaration =
            FunctionDeclaration::only_one_in("(function add ((a Int32) (b Void)) Point a)");
        assert_eq!(function.name().item(), &FunctionName::new("add").unwrap());
        assert_eq!(function.return_type().root().kind(), &TypeName::new("Point").unwrap());
        assert_eq!(
            function.parameters()[0].item().name().item(),
            &VariableName::new("a").unwrap()
        );
        assert_eq!(
            function.parameters()[0].item().declared_type().root().kind(),
            &TypeName::new("Int32").unwrap()
        );
        assert_eq!(
            function.parameters()[1].item().declared_type().root().kind(),
            &TypeName::new("Void").unwrap()
        );
        assert_eq!(function.body().root().show(), "a");
    }

    #[test]
    fn test_parts_of_a_definition_have_spans() {
        let structure: StructDeclaration = StructDeclaration::only_one_in("(struct A (x Int32) (y Int32))");
        let enumeration: EnumDeclaration = EnumDeclaration::only_one_in("(enum B (C) (D Int32))");
        let function: FunctionDeclaration = FunctionDeclaration::only_one_in("(function f ((a Int32)) Int32 a)");
        assert_eq!(
            [
                structure.fields()[0].span(),
                structure.fields()[1].span(),
                enumeration.variants()[0].span(),
                enumeration.variants()[1].span(),
                function.parameters()[0].span(),
            ],
            [
                Span::on_first_line(11, 20),
                Span::on_first_line(21, 30),
                Span::on_first_line(9, 12),
                Span::on_first_line(13, 22),
                Span::on_first_line(14, 23)
            ]
        );
    }

    #[test]
    fn test_let_bindings_and_match_arms_have_spans() {
        // The body starts in column 25.
        let binding_expression: Expression = Expression::of_body("(let ((a x) (b y)) a)");
        let bindings: Vec<Span> =
            expect_shape!(binding_expression.root().kind(), ExpressionKind::Let { bindings } => bindings)
                .iter()
                .map(Spanned::span)
                .collect();
        assert_eq!(bindings, [Span::on_first_line(31, 36), Span::on_first_line(37, 42)]);
        let match_expression: Expression = Expression::of_body("(match s (A a) (b b))");
        let arms: Vec<Span> = expect_shape!(match_expression.root().kind(), ExpressionKind::Match { arms } => arms)
            .iter()
            .map(Spanned::span)
            .collect();
        assert_eq!(arms, [Span::on_first_line(34, 39), Span::on_first_line(40, 45)]);
    }

    #[test]
    fn test_operator_may_name_a_function() {
        assert_eq!(
            FunctionDeclaration::only_one_in("(function <= () Int32 1i32)")
                .name()
                .item()
                .as_str(),
            "<="
        );
    }

    #[test]
    fn test_literal_and_variable_expressions() {
        assert_eq!(
            Expression::of_body("()").root().kind(),
            &ExpressionKind::Literal(LiteralValue::Void)
        );
        assert_eq!(
            Expression::of_body("7u8").root().kind(),
            &ExpressionKind::Literal(LiteralValue::U8(7))
        );
        assert_eq!(Expression::shown("total"), "total");
    }

    #[test]
    fn test_bare_constructor_means_the_same_as_a_call_without_arguments() {
        for name in ["Red", "Color::Red"] {
            for source in [name.to_string(), format!("({name})")] {
                assert_eq!(Expression::shown(&source), format!("({name})"));
            }
        }
    }

    #[test]
    fn test_reserved_words_are_not_expressions_or_patterns() {
        let reserved: ParseErrorKind = ParseErrorKind::Name(NameError::Reserved("if".into()));
        ParseError::assert_in("(function f () Int32 if)", &reserved, 22);
        ParseError::assert_in("(function f () Int32 (match a (if a)))", &reserved, 32);
    }

    #[test]
    fn test_errors_in_nested_expressions_and_patterns_are_propagated() {
        for body in [
            "(let () if)",
            "(let ((a if)) a)",
            "(if if a b)",
            "(if a if b)",
            "(if a b if)",
            "(match if (a a))",
            "(match a (a if))",
            "(match a ((B if) a))",
            "(f if)",
        ] {
            let column: u32 = 22 + u32::try_from(body.rfind("if").unwrap()).unwrap();
            let source: String = format!("(function f () Int32 {body})");
            ParseError::assert_in(&source, &ParseErrorKind::Name(NameError::Reserved("if".into())), column);
        }
    }

    #[test]
    fn test_a_built_in_function_is_not_a_variable() {
        let kind: ParseErrorKind = ParseErrorKind::BuiltinAsName("List::size".into());
        ParseError::assert_in("(function f () Int32 List::size)", &kind, 22);
        ParseError::assert_in("(function f () Int32 (let ((List::size 1i32)) 1i32))", &kind, 29);
        let form: ParseErrorKind = ParseErrorKind::BuiltinAsName("List::map".into());
        ParseError::assert_in("(function f () Int32 (List::map List::map xs))", &form, 33);
    }

    #[test]
    fn test_a_form_is_checked_before_the_forms_inside_it() {
        // In each body the reserved word `if` is written first, but the form around it is at fault too.
        let capitalized: ParseErrorKind = ParseErrorKind::Name(NameError::Capitalized("B".into()));
        ParseError::assert_in("(function f () Int32 (let ((a if) (B c)) a))", &capitalized, 36);
        let lowercase: ParseErrorKind = ParseErrorKind::Name(NameError::NotCapitalized("b".into()));
        ParseError::assert_in("(function f () Int32 (match a (c if) ((b) d)))", &lowercase, 40);
    }

    #[test]
    fn test_tokens_and_lists_are_checked_before_any_form() {
        // The first form is not a definition, but the error that follows it is found first.
        ParseError::assert_in("(foo) \"abc", &ParseErrorKind::UnterminatedString, 7);
        ParseError::assert_in("(foo) )", &ParseErrorKind::UnexpectedClosingParenthesis, 7);
        ParseError::assert_in("(foo) (", &ParseErrorKind::UnclosedList, 7);
    }

    #[test]
    fn test_bare_constructor_pattern_means_the_same_as_one_without_fields() {
        assert_eq!(
            Expression::shown("(match c (Red 1i32) ((Color::Red) 1i32) (other 2i32))"),
            "(match c ((Red) I32(1)) ((Color::Red) I32(1)) (other I32(2)))"
        );
    }

    #[test]
    fn test_field_access() {
        assert_eq!(Expression::shown("point.x"), "(. point x)");
    }

    #[test]
    fn test_chained_field_access_nests_to_the_left() {
        // The body starts in column 25.
        let expression: Expression = Expression::of_body("line.start.x");
        assert_eq!(expression.root().show(), "(. (. line start) x)");
        let start: ExpressionNode<'_> = expression.root().children().next().unwrap();
        let line: ExpressionNode<'_> = start.children().next().unwrap();
        assert_eq!(
            [line.span(), start.span(), expression.root().span()],
            [29, 35, 37].map(|end: u32| Span::on_first_line(25, end))
        );
    }

    #[test]
    fn test_field_access_errors() {
        let capitalized: ParseErrorKind = ParseErrorKind::Name(NameError::Capitalized("B".into()));
        ParseError::assert_in("(function f () Int32 a.B)", &capitalized, 24);
        ParseError::assert_in(
            "(function f () Int32 a.if)",
            &ParseErrorKind::Name(NameError::Reserved("if".into())),
            24,
        );
        let qualified: ParseErrorKind = ParseErrorKind::qualified_a_b();
        ParseError::assert_in("(function f () Int32 a.A::B)", &qualified, 24);
        ParseError::assert_in("(function f () Int32 A::B.x)", &qualified, 22);
        ParseError::assert_in(
            "(function f () Int32 Color.x)",
            &ParseErrorKind::Name(NameError::Capitalized("Color".into())),
            22,
        );
        ParseError::assert_in(
            "(function f () Int32 if.x)",
            &ParseErrorKind::Name(NameError::Reserved("if".into())),
            22,
        );
        ParseError::assert_expected_in(
            "(function f () Int32 (a.b c))",
            ExpectedForm::FunctionOrConstructor,
            FormDescription::FieldAccess,
            23,
        );
        ParseError::assert_expected_in(
            "(function f () Int32 (match a (a.b a)))",
            ExpectedForm::Pattern,
            FormDescription::FieldAccess,
            32,
        );
        ParseError::assert_expected_in(
            "(function a.b () Int32 a)",
            ExpectedForm::FunctionName,
            FormDescription::FieldAccess,
            11,
        );
        let detached: ParseErrorKind = ParseErrorKind::InvalidFieldAccess {
            word: ".x".into(),
            reason: NameError::Empty,
        };
        ParseError::assert_in("(function f () Int32 (g).x)", &detached, 25);
        ParseError::assert_in("(function f () Int32 (g a .x))", &detached, 27);
    }

    #[test]
    fn test_bool_literals_in_field_accesses() {
        // The body starts in column 22.
        for (word, literal, column) in [
            ("a.true", "true", 24),
            ("false.a", "false", 22),
            ("a.b.true", "true", 26),
        ] {
            let source: String = format!("(function f () Int32 {word})");
            let kind: ParseErrorKind = ParseErrorKind::InvalidFieldAccess {
                word: word.into(),
                reason: NameError::Literal(literal.into()),
            };
            ParseError::assert_in(&source, &kind, column);
        }
    }

    #[test]
    fn test_nesting_has_no_limit() {
        const DEPTH: usize = 200_000;
        let source: String = format!(
            "(function f () Int32 {}x{})",
            "(if c ".repeat(DEPTH),
            " y)".repeat(DEPTH)
        );
        let body: Expression = FunctionDeclaration::only_one_in(&source).body().clone();
        let mut node: ExpressionNode<'_> = body.root();
        let mut depth: usize = 0;
        while node.children().len() == 3 {
            node = node.children().nth(1).unwrap();
            depth += 1;
        }
        assert_eq!(depth, DEPTH);
        let chain: String = format!("(function f () Int32 a{})", ".b".repeat(DEPTH));
        let body: Expression = FunctionDeclaration::only_one_in(&chain).body().clone();
        let mut node: ExpressionNode<'_> = body.root();
        let mut depth: usize = 0;
        while let Some(instance) = node.children().next() {
            node = instance;
            depth += 1;
        }
        assert_eq!(depth, DEPTH);
        let patterns: String = format!(
            "(function f () Int32 (match a ({}x{} a)))",
            "(P ".repeat(DEPTH),
            ")".repeat(DEPTH)
        );
        assert!(DefinitionTree::parse(&patterns).is_ok());
    }

    #[test]
    fn test_calls() {
        assert_eq!(Expression::shown("(f)"), "(f)");
        assert_eq!(Expression::shown("(sqrt x)"), "(sqrt x)");
        assert_eq!(Expression::shown("(+ a (* b c) ())"), "(+ a (* b c) Void)");
    }

    #[test]
    fn test_constructions() {
        assert_eq!(Expression::shown("(Empty)"), "(Empty)");
        assert_eq!(Expression::shown("(Shape::Point)"), "(Shape::Point)");
        assert_eq!(Expression::shown("(Pair a b)"), "(Pair a b)");
    }

    #[test]
    fn test_names_that_must_be_capitalized() {
        for (source, name, column) in [
            ("(struct a)", "a", 9),
            ("(enum a)", "a", 7),
            ("(enum A (b))", "b", 10),
            ("(function f () point a)", "point", 16),
            ("(function f () Int32 (match a ((point) a)))", "point", 33),
        ] {
            let kind: ParseErrorKind = ParseErrorKind::Name(NameError::NotCapitalized(name.into()));
            ParseError::assert_in(source, &kind, column);
        }
    }

    #[test]
    fn test_void_value_is_not_a_type_name() {
        ParseError::assert_expected_in("(new-type A ())", ExpectedForm::TypeName, FormDescription::Void, 13);
    }

    #[test]
    fn test_names_that_must_not_be_capitalized() {
        for (source, column) in [
            ("(struct A (B Int32))", 12),
            ("(function B () Int32 a)", 11),
            ("(function f ((B Int32)) Int32 a)", 15),
            ("(function f () Int32 (let ((B a)) a))", 29),
        ] {
            let kind: ParseErrorKind = ParseErrorKind::Name(NameError::Capitalized("B".into()));
            ParseError::assert_in(source, &kind, column);
        }
    }

    #[test]
    fn test_let_bindings() {
        for (source, expected) in [
            ("(let () z)", "(let () z)"),
            ("(let ((a x)) z)", "(let ((a x)) z)"),
            ("(let ((a x) (b a)) z)", "(let ((a x) (b a)) z)"),
            ("(let ((a (let ((b 1i32)) b))) a)", "(let ((a (let ((b I32(1))) b))) a)"),
        ] {
            assert_eq!(Expression::shown(source), expected);
        }
    }

    #[test]
    fn test_if() {
        assert_eq!(Expression::shown("(if c a b)"), "(if c a b)");
        assert_eq!(
            Expression::shown("(if (if p q r) a (if c a b))"),
            "(if (if p q r) a (if c a b))"
        );
    }

    #[test]
    fn test_match_arm_counts() {
        for source in ["(match s)", "(match s (x x))", "(match s ((A) a) (x x))"] {
            assert_eq!(Expression::shown(source), source);
        }
    }

    #[test]
    fn test_nested_patterns() {
        let source: &str = "(match id ((UserId (Uuid raw_str) (Shape::Point)) raw_str))";
        assert_eq!(Expression::shown(source), source);
    }

    #[test]
    fn test_non_definitions_at_top_level() {
        ParseError::assert_expected_in("x", ExpectedForm::Definition, FormDescription::Name, 1);
        ParseError::assert_expected_in("1i32", ExpectedForm::Definition, FormDescription::Literal, 1);
        ParseError::assert_expected_in("()", ExpectedForm::Definition, FormDescription::Void, 1);
        ParseError::assert_expected_in("(foo)", ExpectedForm::Definition, FormDescription::Name, 2);
        ParseError::assert_expected_in("(if a b c)", ExpectedForm::Definition, FormDescription::ReservedWord, 2);
        ParseError::assert_expected_in("((struct A))", ExpectedForm::Definition, FormDescription::List, 2);
    }

    #[test]
    fn test_malformed_definitions() {
        ParseError::assert_malformed_in("(struct)", FormUsage::Struct, 1);
        ParseError::assert_malformed_in("(struct A x)", FormUsage::Field, 11);
        ParseError::assert_malformed_in("(struct A ())", FormUsage::Field, 11);
        ParseError::assert_malformed_in("(struct A (Int32))", FormUsage::Field, 11);
        ParseError::assert_malformed_in("(struct A (x Int32 Int32))", FormUsage::Field, 11);
        ParseError::assert_malformed_in("(enum)", FormUsage::Enum, 1);
        ParseError::assert_malformed_in("(enum A B)", FormUsage::Variant, 9);
        ParseError::assert_malformed_in("(enum A ())", FormUsage::Variant, 9);
        ParseError::assert_malformed_in("(function f () Int32)", FormUsage::Function, 1);
        ParseError::assert_malformed_in("(function f () Int32 a b)", FormUsage::Function, 1);
        ParseError::assert_malformed_in("(function f x Int32 a)", FormUsage::Function, 13);
        ParseError::assert_malformed_in("(function f (x) Int32 a)", FormUsage::Parameter, 14);
        ParseError::assert_malformed_in("(function f ((x)) Int32 a)", FormUsage::Parameter, 14);
    }

    #[test]
    fn test_malformed_expressions() {
        // The body starts in column 22.
        let cases: [(&str, FormUsage, u32); 8] = [
            ("(let ())", FormUsage::Let, 0),
            ("(let x x)", FormUsage::Let, 5),
            ("(let (x) x)", FormUsage::Binding, 6),
            ("(if a b)", FormUsage::If, 0),
            ("(if a b c d)", FormUsage::If, 0),
            ("(match)", FormUsage::Match, 0),
            ("(match x y)", FormUsage::Arm, 9),
            ("(match x (y))", FormUsage::Arm, 9),
        ];
        for (body, usage, offset) in cases {
            ParseError::assert_malformed_in(&format!("(function f () Int32 {body})"), usage, 22 + offset);
        }
    }

    #[test]
    fn test_misplaced_forms() {
        ParseError::assert_expected_in("(struct 1i32)", ExpectedForm::StructName, FormDescription::Literal, 9);
        ParseError::assert_expected_in(
            "(struct A (1i32 Int32))",
            ExpectedForm::FieldName,
            FormDescription::Literal,
            12,
        );
        ParseError::assert_expected_in(
            "(struct A (x ((List) Int32)))",
            ExpectedForm::TypeConstructorName,
            FormDescription::List,
            15,
        );
        ParseError::assert_malformed_in("(struct A (x (List)))", FormUsage::AppliedType, 14);
        ParseError::assert_expected_in(
            "(enum A (B 1i32))",
            ExpectedForm::TypeName,
            FormDescription::Literal,
            12,
        );
        ParseError::assert_expected_in(
            "(function f ((a 1i32)) Int32 a)",
            ExpectedForm::TypeName,
            FormDescription::Literal,
            17,
        );
        ParseError::assert_expected_in("(enum (A))", ExpectedForm::EnumName, FormDescription::List, 7);
        ParseError::assert_expected_in(
            "(enum A (1i32))",
            ExpectedForm::VariantName,
            FormDescription::Literal,
            10,
        );
        ParseError::assert_expected_in(
            "(function () () Int32 a)",
            ExpectedForm::FunctionName,
            FormDescription::Void,
            11,
        );
        ParseError::assert_expected_in(
            "(function f ((1i32 Int32)) Int32 a)",
            ExpectedForm::ParameterName,
            FormDescription::Literal,
            15,
        );
        ParseError::assert_expected_in(
            "(function f () 1i32 a)",
            ExpectedForm::TypeName,
            FormDescription::Literal,
            16,
        );
        ParseError::assert_expected_in(
            "(function f () Int32 (1i32))",
            ExpectedForm::FunctionOrConstructor,
            FormDescription::Literal,
            23,
        );
        ParseError::assert_expected_in(
            "(function f () Int32 ((g) a))",
            ExpectedForm::FunctionOrConstructor,
            FormDescription::List,
            23,
        );
        ParseError::assert_expected_in(
            "(function f () Int32 (let ((1i32 a)) a))",
            ExpectedForm::VariableName,
            FormDescription::Literal,
            29,
        );
        ParseError::assert_expected_in(
            "(function f () Int32 (match a (1i32 a)))",
            ExpectedForm::Pattern,
            FormDescription::Literal,
            32,
        );
        ParseError::assert_expected_in(
            "(function f () Int32 (match a (() a)))",
            ExpectedForm::Pattern,
            FormDescription::Void,
            32,
        );
        ParseError::assert_expected_in(
            "(function f () Int32 (match a ((1i32) a)))",
            ExpectedForm::ConstructorName,
            FormDescription::Literal,
            33,
        );
    }

    #[test]
    fn test_reserved_words() {
        let reserved: fn(&str) -> NameError = |word: &str| NameError::Reserved(word.into());
        let lowercase: fn(&str) -> NameError = |word: &str| NameError::NotCapitalized(word.into());
        for (source, error, column) in [
            ("(struct if)", lowercase("if"), 9),
            ("(function f () match a)", lowercase("match"), 16),
            ("(function f () Int32 let)", reserved("let"), 22),
            ("(function f () Int32 (function))", reserved("function"), 23),
            ("(struct function-host)", lowercase("function-host"), 9),
            ("(function f () Int32 (match a (enum a)))", reserved("enum"), 32),
            ("(function f () Int32 (match a ((struct) a)))", lowercase("struct"), 33),
        ] {
            ParseError::assert_in(source, &ParseErrorKind::Name(error), column);
        }
    }

    #[test]
    fn test_qualified_names_where_unqualified_required() {
        for (source, column) in [("(struct A::B)", 9), ("(function f () A::B a)", 16)] {
            let kind: ParseErrorKind = ParseErrorKind::qualified_a_b();
            ParseError::assert_in(source, &kind, column);
        }
    }

    #[test]
    fn test_builtin_names_are_not_reserved() {
        for body in ["(+ a b)", "(== a b)", "(List::map sqrt values)", "(Option::Some a)"] {
            assert_eq!(Expression::shown(body), body);
        }
        for source in [
            "(function sqrt ((size Int32)) Int32 size)",
            "(function == () Int32 1i32)",
            "(struct List)",
        ] {
            assert!(DefinitionTree::parse(source).is_ok(), "{source}");
        }
    }

    #[test]
    fn test_truncated_and_damaged_source_never_panics() {
        let source: &str = "(struct P (x Float64)) # é\n(enum E (A Int32) (B))\n\
                            (function f ((p P)) Int32 (let ((c '\\u{41}') (s \"é\\n\")) \
                            (match p ((P x) (if true -1i32 2i32)))))";
        assert_eq!(DefinitionTree::parse(source).unwrap().definitions().len(), 3);
        let boundaries: Vec<usize> = source.char_indices().map(|(index, _)| index).collect();
        for &boundary in &boundaries {
            let (head, tail): (&str, &str) = source.split_at(boundary);
            let _parsed_prefix: Result<DefinitionTree, ParseError> = DefinitionTree::parse(head);
            let _parsed_suffix: Result<DefinitionTree, ParseError> = DefinitionTree::parse(tail);
            for inserted in ["(", ")", "\"", "'", "\\", "#", ":", " 1 "] {
                let _parsed_damaged: Result<DefinitionTree, ParseError> =
                    DefinitionTree::parse(&format!("{head}{inserted}{tail}"));
            }
        }
    }

    #[test]
    fn test_types_that_a_type_constructor_makes() {
        for written in [
            "(List Int32)",
            "(Set (List Char))",
            "(Option Point)",
            "(Map String (List (Option Float64)))",
        ] {
            let function: FunctionDeclaration =
                FunctionDeclaration::only_one_in(&format!("(function f () {written} 1i32)"));
            assert_eq!(function.return_type().root().show(), written);
        }
        let declaration: StructDeclaration = StructDeclaration::only_one_in("(struct Node (children (List Node)))");
        let declared_type: &TypeExpression = declaration.fields()[0].item().declared_type();
        assert_eq!(declared_type.root().span(), Span::on_first_line(24, 35));
    }

    #[test]
    fn test_types_nest_without_limit() {
        let written: String = format!("{}Int32{}", "(List ".repeat(100_000), ")".repeat(100_000));
        let function: FunctionDeclaration =
            FunctionDeclaration::only_one_in(&format!("(function f () {written} 1i32)"));
        assert_eq!(function.return_type().nodes().count(), 100_001);
    }

    #[test]
    fn test_collection_and_option_expressions() {
        for (source, shown) in [
            ("(list a)", "(list a)"),
            ("(list a b (list c))", "(list a b (list c))"),
            ("(empty (Map Int32 (Set Char)))", "(empty (Map Int32 (Set Char)))"),
            ("(Option::Some x)", "(Option::Some x)"),
            ("(Option::None (List Int32))", "(Option::None (List Int32))"),
            ("(List::map double xs)", "(List::map double xs)"),
            ("(List::map List::size xs)", "(List::map List::size xs)"),
            ("(List::fold + zero xs)", "(List::fold + zero xs)"),
        ] {
            assert_eq!(Expression::shown(source), shown);
        }
    }

    #[test]
    fn test_malformed_collection_and_option_expressions() {
        for (body, usage) in [
            ("(list)", FormUsage::List),
            ("(empty)", FormUsage::Empty),
            ("(empty Int32 Int32)", FormUsage::Empty),
            ("(Option::Some)", FormUsage::OptionSome),
            ("(Option::Some a b)", FormUsage::OptionSome),
            ("Option::Some", FormUsage::OptionSome),
            ("(Option::None)", FormUsage::OptionNone),
            ("(Option::None a b)", FormUsage::OptionNone),
            ("Option::None", FormUsage::OptionNone),
            ("(List::map f)", FormUsage::Map),
            ("(List::map f a b)", FormUsage::Map),
            ("(List::fold f a)", FormUsage::Fold(FoldKind::List)),
            ("(Set::fold f a b c)", FormUsage::Fold(FoldKind::Set)),
            ("(Map::fold f a)", FormUsage::Fold(FoldKind::Map)),
        ] {
            ParseError::assert_malformed_in(&format!("(function f () Int32 {body})"), usage, 22);
        }
    }

    #[test]
    fn test_errors_in_the_parts_of_collection_forms_are_propagated() {
        for (body, expected, column) in [
            ("(empty 1i32)", ExpectedForm::TypeName, 29),
            ("(Option::None 1i32)", ExpectedForm::TypeName, 36),
            ("(List::map 1i32 a)", ExpectedForm::FunctionName, 33),
            ("(List::fold 1i32 a b)", ExpectedForm::FunctionName, 34),
        ] {
            let source: String = format!("(function f () Int32 {body})");
            ParseError::assert_expected_in(&source, expected, FormDescription::Literal, column);
        }
    }
}

//! Interpretation of S-expressions as definitions, expressions, and patterns.

use crate::error::ParseError;
use crate::error::ParseErrorKind;
use crate::form::Form;
use crate::form::FormKind;
use crate::lexer::FieldChain;
use crate::nesting_limit::NestingLimit;
use crate::span::Span;
use crate::span::Spanned;
use crate::symbol::Keyword;
use crate::symbol::Symbol;
use crate::syntax::ConstructorName;
use crate::syntax::Definition;
use crate::syntax::EnumDeclaration;
use crate::syntax::Expression;
use crate::syntax::ExpressionKind;
use crate::syntax::FieldDeclaration;
use crate::syntax::FunctionDeclaration;
use crate::syntax::HostFunctionDeclaration;
use crate::syntax::LetBinding;
use crate::syntax::MatchArm;
use crate::syntax::NewTypeDeclaration;
use crate::syntax::Parameter;
use crate::syntax::Pattern;
use crate::syntax::PatternKind;
use crate::syntax::StructDeclaration;
use crate::syntax::SyntaxTree;
use crate::syntax::TypeName;
use crate::syntax::TypeReference;
use crate::syntax::VariantDeclaration;
use carbide_ast::FunctionName;
use carbide_ast::LiteralValue;
use carbide_ast::VariableName;
use carbide_types::EnumName;
use carbide_types::FieldName;
use carbide_types::NewTypeName;
use carbide_types::StructName;
use carbide_types::VariantName;
use smol_str::SmolStr;

const DEFINITION: &str = "a `new-type`, `struct`, `enum`, `function`, or `function-host` definition";
const NEW_TYPE_USAGE: &str = "(new-type Name Type)";
const STRUCT_USAGE: &str = "(struct Name (field Type)...)";
const FIELD_USAGE: &str = "(field Type)";
const ENUM_USAGE: &str = "(enum Name variant...)";
const VARIANT_USAGE: &str = "(Name Type...)";
const FUNCTION_USAGE: &str = "(function name ((parameter Type)...) ReturnType body)";
const HOST_FUNCTION_USAGE: &str = "(function-host name ((parameter Type)...) ReturnType)";
const PARAMETER_USAGE: &str = "(name Type)";
const APPLIED_TYPE_USAGE: &str = "(Constructor Type...)";
const EMPTY_USAGE: &str = "(empty Type)";
const NONE_USAGE: &str = "(Option::None Type)";
const NONE: &str = "Option::None";
const LET_USAGE: &str = "(let ((name value)...) body)";
const BINDING_USAGE: &str = "(name value)";
const IF_USAGE: &str = "(if condition consequent alternative)";
const MATCH_USAGE: &str = "(match scrutinee (pattern body)...)";
const ARM_USAGE: &str = "(pattern body)";

/// A symbol where either a constructor or a plain name may stand.
enum NameOrConstructor<Name> {
    Name(Spanned<Name>),
    Constructor(Spanned<ConstructorName>),
}

impl SyntaxTree {
    /// Parses a whole source text, stopping at the first error.
    pub fn parse(source: &str) -> Result<Self, ParseError> {
        Self::parse_with_limit(source, NestingLimit::DEFAULT)
    }

    /// Parses a whole source text that may nest as deeply as `limit` allows, stopping at the first error.
    pub fn parse_with_limit(source: &str, limit: NestingLimit) -> Result<Self, ParseError> {
        let forms: Vec<Form> = Form::read_all(source, limit)?;
        let definitions: Vec<Spanned<Definition>> = Form::parse_each(&forms, Definition::parse)?;
        Ok(Self::new(definitions))
    }
}

impl<Item> Spanned<Item> {
    fn error(&self, kind: ParseErrorKind) -> ParseError {
        ParseError::new(kind, self.span())
    }
}

impl Spanned<Symbol> {
    /// This symbol, unless it is a reserved word.
    fn unreserved(self) -> Result<Self, ParseError> {
        match self.item().keyword() {
            Some(keyword) => Err(self.error(ParseErrorKind::ReservedWord(keyword))),
            None => Ok(self),
        }
    }

    /// The name of a type, as written where a type is declared or mentioned.
    fn type_name(self) -> Result<Spanned<TypeName>, ParseError> {
        let span: Span = self.span();
        let name: TypeName =
            TypeName::new(self.into_item()).map_err(|kind: ParseErrorKind| ParseError::new(kind, span))?;
        Ok(Spanned::new(name, span))
    }

    fn constructor_name(self) -> Result<Spanned<ConstructorName>, ParseError> {
        let span: Span = self.span();
        let name: ConstructorName = ConstructorName::new(self.into_item())
            .map_err(|symbol: Symbol| ParseError::new(ParseErrorKind::NotCapitalized(symbol), span))?;
        Ok(Spanned::new(name, span))
    }

    /// The name of anything other than a type or constructor.
    fn plain_name<Name: From<SmolStr>>(self) -> Result<Spanned<Name>, ParseError> {
        if self.item().is_qualified() {
            return Err(self.error(ParseErrorKind::QualifiedName(self.item().clone())));
        }
        if self.item().is_capitalized() {
            return Err(self.error(ParseErrorKind::Capitalized(self.item().clone())));
        }
        Ok(self.map(Symbol::into_name))
    }

    /// A constructor if the symbol is capitalized and otherwise a plain name.
    fn name_or_constructor<Name: From<SmolStr>>(self) -> NameOrConstructor<Name> {
        let span: Span = self.span();
        match ConstructorName::new(self.into_item()) {
            Ok(constructor) => NameOrConstructor::Constructor(Spanned::new(constructor, span)),
            // Only capitalized symbols can be qualified, so this one is a plain name.
            Err(symbol) => NameOrConstructor::Name(Spanned::new(symbol.into_name(), span)),
        }
    }

    /// A part of a field access, which is a plain name.
    fn part_of_field_access<Name: From<SmolStr>>(&self) -> Result<Spanned<Name>, ParseError> {
        self.clone().unreserved()?.plain_name()
    }
}

impl Form {
    fn parse_each<Item>(
        forms: &[Form],
        parse: impl FnMut(&Form) -> Result<Item, ParseError>,
    ) -> Result<Vec<Item>, ParseError> {
        forms.iter().map(parse).collect()
    }

    /// The reserved word this form is, if it is one.
    fn keyword(&self) -> Option<Keyword> {
        match self.item() {
            FormKind::Symbol(symbol) => symbol.keyword(),
            _ => None,
        }
    }

    fn unexpected(&self, expected: &'static str) -> ParseError {
        self.error(ParseErrorKind::Expected {
            expected,
            found: self.description(),
        })
    }

    fn malformed(&self, usage: &'static str) -> ParseError {
        self.error(ParseErrorKind::MalformedForm { usage })
    }

    fn list_items(&self, usage: &'static str) -> Result<&[Form], ParseError> {
        match self.item() {
            FormKind::List(items) => Ok(items),
            _ => Err(self.malformed(usage)),
        }
    }

    /// The elements of a list that must have exactly `LENGTH` of them.
    fn list_of<const LENGTH: usize>(&self, usage: &'static str) -> Result<&[Form; LENGTH], ParseError> {
        <&[Form; LENGTH]>::try_from(self.list_items(usage)?).map_err(|_| self.malformed(usage))
    }

    /// A symbol that is not a reserved word.
    fn symbol(&self, expected: &'static str) -> Result<Spanned<Symbol>, ParseError> {
        let FormKind::Symbol(symbol) = self.item() else {
            return Err(self.unexpected(expected));
        };
        Spanned::new(symbol.clone(), self.span()).unreserved()
    }

    /// The name of a type or variant being declared.
    fn capitalized_name<Name: From<SmolStr>>(&self, expected: &'static str) -> Result<Spanned<Name>, ParseError> {
        Ok(self.symbol(expected)?.type_name()?.map(TypeName::into_name))
    }

    /// The name of anything other than a type or constructor.
    fn uncapitalized_name<Name: From<SmolStr>>(&self, expected: &'static str) -> Result<Spanned<Name>, ParseError> {
        self.symbol(expected)?.plain_name()
    }

    fn name_or_constructor<Name: From<SmolStr>>(
        &self,
        expected: &'static str,
    ) -> Result<NameOrConstructor<Name>, ParseError> {
        Ok(self.symbol(expected)?.name_or_constructor())
    }

    fn type_reference(&self) -> Result<Spanned<TypeReference>, ParseError> {
        const EXPECTED: &str = "a type name";
        match self.item() {
            FormKind::List(items) if items.is_empty() => Ok(Spanned::new(TypeReference::Unit, self.span())),
            FormKind::List(items) => {
                let constructor: Spanned<TypeName> = items[0].symbol(EXPECTED)?.type_name()?;
                if items.len() == 1 {
                    return Err(self.malformed(APPLIED_TYPE_USAGE));
                }
                let arguments: Vec<Spanned<TypeReference>> = Form::parse_each(&items[1..], Self::type_reference)?;
                Ok(Spanned::new(
                    TypeReference::Applied {
                        constructor: constructor.into_item(),
                        arguments,
                    },
                    self.span(),
                ))
            }
            _ => Ok(self.symbol(EXPECTED)?.type_name()?.map(TypeReference::Named)),
        }
    }
}

impl Definition {
    fn parse(form: &Form) -> Result<Spanned<Self>, ParseError> {
        let FormKind::List(items) = form.item() else {
            return Err(form.unexpected(DEFINITION));
        };
        let Some((head, operands)) = items.split_first() else {
            return Err(form.unexpected(DEFINITION));
        };
        let definition: Self = match head.keyword() {
            Some(Keyword::NewType) => Self::NewType(NewTypeDeclaration::parse(form, operands)?),
            Some(Keyword::Struct) => Self::Struct(StructDeclaration::parse(form, operands)?),
            Some(Keyword::Enum) => Self::Enum(EnumDeclaration::parse(form, operands)?),
            Some(Keyword::Function) => Self::Function(FunctionDeclaration::parse(form, operands)?),
            Some(Keyword::FunctionHost) => Self::HostFunction(HostFunctionDeclaration::parse(form, operands)?),
            Some(Keyword::Let | Keyword::If | Keyword::Match | Keyword::Empty) | None => {
                return Err(head.unexpected(DEFINITION))
            }
        };
        Ok(Spanned::new(definition, form.span()))
    }
}

impl NewTypeDeclaration {
    fn parse(form: &Form, operands: &[Form]) -> Result<Self, ParseError> {
        let [name, wrapped_type] = operands else {
            return Err(form.malformed(NEW_TYPE_USAGE));
        };
        let name: Spanned<NewTypeName> = name.capitalized_name("a new-type name")?;
        Ok(Self::new(name, wrapped_type.type_reference()?))
    }
}

impl StructDeclaration {
    fn parse(form: &Form, operands: &[Form]) -> Result<Self, ParseError> {
        let Some((name, fields)) = operands.split_first() else {
            return Err(form.malformed(STRUCT_USAGE));
        };
        let name: Spanned<StructName> = name.capitalized_name("a struct name")?;
        Ok(Self::new(name, Form::parse_each(fields, FieldDeclaration::parse)?))
    }
}

impl FieldDeclaration {
    fn parse(form: &Form) -> Result<Self, ParseError> {
        let [name, declared_type] = form.list_of(FIELD_USAGE)?;
        let name: Spanned<FieldName> = name.uncapitalized_name("a field name")?;
        Ok(Self::new(name, declared_type.type_reference()?))
    }
}

impl EnumDeclaration {
    fn parse(form: &Form, operands: &[Form]) -> Result<Self, ParseError> {
        let Some((name, variants)) = operands.split_first() else {
            return Err(form.malformed(ENUM_USAGE));
        };
        let name: Spanned<EnumName> = name.capitalized_name("an enum name")?;
        Ok(Self::new(name, Form::parse_each(variants, VariantDeclaration::parse)?))
    }
}

impl VariantDeclaration {
    fn parse(form: &Form) -> Result<Self, ParseError> {
        let Some((name, payload_types)) = form.list_items(VARIANT_USAGE)?.split_first() else {
            return Err(form.malformed(VARIANT_USAGE));
        };
        let name: Spanned<VariantName> = name.capitalized_name("a variant name")?;
        Ok(Self::new(name, Form::parse_each(payload_types, Form::type_reference)?))
    }
}

impl FunctionDeclaration {
    fn parse(form: &Form, operands: &[Form]) -> Result<Self, ParseError> {
        let [name, parameters, return_type, body] = operands else {
            return Err(form.malformed(FUNCTION_USAGE));
        };
        let name: Spanned<FunctionName> = name.uncapitalized_name("a function name")?;
        let parameters: Vec<Parameter> = Form::parse_each(parameters.list_items(FUNCTION_USAGE)?, Parameter::parse)?;
        let return_type: Spanned<TypeReference> = return_type.type_reference()?;
        Ok(Self::new(name, parameters, return_type, Expression::parse(body)?))
    }
}

impl HostFunctionDeclaration {
    fn parse(form: &Form, operands: &[Form]) -> Result<Self, ParseError> {
        let [name, parameters, return_type] = operands else {
            return Err(form.malformed(HOST_FUNCTION_USAGE));
        };
        let name: Spanned<FunctionName> = name.uncapitalized_name("a function name")?;
        let parameters: Vec<Parameter> =
            Form::parse_each(parameters.list_items(HOST_FUNCTION_USAGE)?, Parameter::parse)?;
        Ok(Self::new(name, parameters, return_type.type_reference()?))
    }
}

impl Parameter {
    fn parse(form: &Form) -> Result<Self, ParseError> {
        let [name, declared_type] = form.list_of(PARAMETER_USAGE)?;
        let name: Spanned<VariableName> = name.uncapitalized_name("a parameter name")?;
        Ok(Self::new(name, declared_type.type_reference()?))
    }
}

impl Expression {
    fn parse(form: &Form) -> Result<Self, ParseError> {
        let kind: ExpressionKind = match form.item() {
            FormKind::Literal(literal) => ExpressionKind::Literal(literal.clone()),
            FormKind::FieldAccess { instance, fields } => return Self::parse_field_access(instance, fields),
            FormKind::Symbol(_) => {
                let symbol: Spanned<Symbol> = form.symbol("a variable or constructor")?;
                if symbol.item().is_written_as(NONE) {
                    return Err(form.malformed(NONE_USAGE));
                }
                match symbol.name_or_constructor() {
                    NameOrConstructor::Name(name) => ExpressionKind::Variable(name.into_item()),
                    NameOrConstructor::Constructor(constructor) => ExpressionKind::Construct {
                        constructor,
                        arguments: Vec::new(),
                    },
                }
            }
            FormKind::List(items) => match items.split_first() {
                None => ExpressionKind::Literal(LiteralValue::Unit),
                Some((head, operands)) => ExpressionKind::parse_list(form, head, operands)?,
            },
        };
        Ok(Self::new(kind, form.span()))
    }

    fn parse_field_access(instance: &Spanned<Symbol>, fields: &FieldChain) -> Result<Self, ParseError> {
        let instance: Spanned<VariableName> = instance.part_of_field_access()?;
        fields.iter().try_fold(
            instance.map(ExpressionKind::Variable),
            |instance: Self, field: &Spanned<Symbol>| {
                let field: Spanned<FieldName> = field.part_of_field_access()?;
                let span: Span = Span::new(instance.span().start(), field.span().end());
                let kind: ExpressionKind = ExpressionKind::FieldAccess {
                    instance: Box::new(instance),
                    field,
                };
                Ok(Self::new(kind, span))
            },
        )
    }

    fn parse_boxed(form: &Form) -> Result<Box<Self>, ParseError> {
        Self::parse(form).map(Box::new)
    }
}

impl ExpressionKind {
    fn parse_list(form: &Form, head: &Form, operands: &[Form]) -> Result<Self, ParseError> {
        match head.keyword() {
            Some(Keyword::Let) => Self::parse_let(form, operands),
            Some(Keyword::If) => Self::parse_if(form, operands),
            Some(Keyword::Match) => Self::parse_match(form, operands),
            Some(Keyword::Empty) => Self::parse_empty(form, operands),
            Some(Keyword::NewType | Keyword::Struct | Keyword::Enum | Keyword::Function | Keyword::FunctionHost)
            | None => Self::parse_application(head, operands),
        }
    }

    fn parse_application(head: &Form, operands: &[Form]) -> Result<Self, ParseError> {
        const EXPECTED: &str = "a function or constructor name";
        let symbol: Spanned<Symbol> = head.symbol(EXPECTED)?;
        if symbol.item().is_written_as(NONE) {
            return Self::parse_empty_option(head, operands);
        }
        let callee: NameOrConstructor<FunctionName> = symbol.name_or_constructor();
        let arguments: Vec<Expression> = Form::parse_each(operands, Expression::parse)?;
        Ok(match callee {
            NameOrConstructor::Name(function) => Self::Call { function, arguments },
            NameOrConstructor::Constructor(constructor) => Self::Construct { constructor, arguments },
        })
    }

    fn parse_empty(form: &Form, operands: &[Form]) -> Result<Self, ParseError> {
        let [collection_type] = operands else {
            return Err(form.malformed(EMPTY_USAGE));
        };
        Ok(Self::Empty {
            collection_type: collection_type.type_reference()?,
        })
    }

    /// `head` is the `None` of `(Option::None Type)`.
    fn parse_empty_option(head: &Form, operands: &[Form]) -> Result<Self, ParseError> {
        let [element_type] = operands else {
            return Err(head.malformed(NONE_USAGE));
        };
        Ok(Self::EmptyOption {
            element_type: element_type.type_reference()?,
        })
    }

    fn parse_let(form: &Form, operands: &[Form]) -> Result<Self, ParseError> {
        let [bindings, body] = operands else {
            return Err(form.malformed(LET_USAGE));
        };
        Ok(Self::Let {
            bindings: Form::parse_each(bindings.list_items(LET_USAGE)?, LetBinding::parse)?,
            body: Expression::parse_boxed(body)?,
        })
    }

    fn parse_if(form: &Form, operands: &[Form]) -> Result<Self, ParseError> {
        let [condition, consequent, alternative] = operands else {
            return Err(form.malformed(IF_USAGE));
        };
        Ok(Self::If {
            condition: Expression::parse_boxed(condition)?,
            consequent: Expression::parse_boxed(consequent)?,
            alternative: Expression::parse_boxed(alternative)?,
        })
    }

    fn parse_match(form: &Form, operands: &[Form]) -> Result<Self, ParseError> {
        let Some((scrutinee, arms)) = operands.split_first() else {
            return Err(form.malformed(MATCH_USAGE));
        };
        Ok(Self::Match {
            scrutinee: Expression::parse_boxed(scrutinee)?,
            arms: Form::parse_each(arms, MatchArm::parse)?,
        })
    }
}

impl LetBinding {
    fn parse(form: &Form) -> Result<Self, ParseError> {
        let [name, value] = form.list_of(BINDING_USAGE)?;
        let name: Spanned<VariableName> = name.uncapitalized_name("a variable name")?;
        Ok(Self::new(name, Expression::parse(value)?))
    }
}

impl MatchArm {
    fn parse(form: &Form) -> Result<Self, ParseError> {
        let [pattern, body] = form.list_of(ARM_USAGE)?;
        Ok(Self::new(Pattern::parse(pattern)?, Expression::parse(body)?))
    }
}

impl Pattern {
    fn parse(form: &Form) -> Result<Self, ParseError> {
        const EXPECTED: &str = "a pattern";
        let kind: PatternKind = match form.item() {
            FormKind::Literal(_) | FormKind::FieldAccess { .. } => return Err(form.unexpected(EXPECTED)),
            FormKind::Symbol(_) => match form.name_or_constructor(EXPECTED)? {
                NameOrConstructor::Name(name) => PatternKind::Binding(name.into_item()),
                NameOrConstructor::Constructor(constructor) => PatternKind::Constructor {
                    constructor,
                    fields: Vec::new(),
                },
            },
            FormKind::List(items) => {
                let Some((constructor, fields)) = items.split_first() else {
                    return Err(form.unexpected(EXPECTED));
                };
                PatternKind::Constructor {
                    constructor: constructor.symbol("a constructor name")?.constructor_name()?,
                    fields: Form::parse_each(fields, Self::parse)?,
                }
            }
        };
        Ok(Self::new(kind, form.span()))
    }
}

#[cfg(test)]
mod tests {
    use super::APPLIED_TYPE_USAGE;
    use super::ARM_USAGE;
    use super::BINDING_USAGE;
    use super::DEFINITION;
    use super::EMPTY_USAGE;
    use super::ENUM_USAGE;
    use super::FIELD_USAGE;
    use super::FUNCTION_USAGE;
    use super::HOST_FUNCTION_USAGE;
    use super::IF_USAGE;
    use super::LET_USAGE;
    use super::MATCH_USAGE;
    use super::NEW_TYPE_USAGE;
    use super::NONE_USAGE;
    use super::PARAMETER_USAGE;
    use super::STRUCT_USAGE;
    use super::VARIANT_USAGE;
    use crate::error::FormDescription;
    use crate::error::ParseError;
    use crate::error::ParseErrorKind;
    use crate::nesting_limit::NestingLimit;
    use crate::span::SourcePosition;
    use crate::span::Span;
    use crate::span::Spanned;
    use crate::symbol::Keyword;
    use crate::symbol::Symbol;
    use crate::syntax::ConstructorName;
    use crate::syntax::Definition;
    use crate::syntax::EnumDeclaration;
    use crate::syntax::Expression;
    use crate::syntax::ExpressionKind;
    use crate::syntax::FieldDeclaration;
    use crate::syntax::FunctionDeclaration;
    use crate::syntax::HostFunctionDeclaration;
    use crate::syntax::LetBinding;
    use crate::syntax::MatchArm;
    use crate::syntax::NewTypeDeclaration;
    use crate::syntax::Pattern;
    use crate::syntax::PatternKind;
    use crate::syntax::StructDeclaration;
    use crate::syntax::SyntaxTree;
    use crate::syntax::TypeName;
    use crate::syntax::TypeReference;
    use crate::syntax::VariantDeclaration;
    use carbide_ast::FunctionName;
    use carbide_ast::LiteralValue;
    use carbide_ast::VariableName;
    use carbide_types::EnumName;
    use carbide_types::NewTypeName;
    use carbide_types::StructName;

    /// Takes apart a value that a test knows to have a particular shape.
    macro_rules! expect_shape {
        ($value:expr, $pattern:pat => $bound:expr) => {
            match $value {
                $pattern => $bound,
                other => panic!("unexpected shape: {other:?}"),
            }
        };
    }

    fn parse_one(source: &str) -> Definition {
        let tree: SyntaxTree = SyntaxTree::parse(source).unwrap();
        expect_shape!(tree.definitions(), [only] => only.item().clone())
    }

    fn parse_function(source: &str) -> FunctionDeclaration {
        expect_shape!(parse_one(source), Definition::Function(function) => function)
    }

    fn parse_body(body: &str) -> Expression {
        parse_function(&format!("(function main () Int32 {body})"))
            .body()
            .clone()
    }

    fn parse_struct(source: &str) -> StructDeclaration {
        expect_shape!(parse_one(source), Definition::Struct(declaration) => declaration)
    }

    fn parse_enum(source: &str) -> EnumDeclaration {
        expect_shape!(parse_one(source), Definition::Enum(declaration) => declaration)
    }

    fn named(text: &str) -> TypeReference {
        TypeReference::Named(TypeName::new(Symbol::new(text).unwrap()).unwrap())
    }

    fn variable(expression: &Expression) -> &str {
        expect_shape!(expression.item(), ExpressionKind::Variable(name) => name.as_str())
    }

    fn call(expression: &Expression) -> (&str, &[Expression]) {
        expect_shape!(
            expression.item(),
            ExpressionKind::Call { function, arguments } => (function.item().as_str(), arguments)
        )
    }

    fn construction(expression: &Expression) -> (String, &[Expression]) {
        expect_shape!(
            expression.item(),
            ExpressionKind::Construct { constructor, arguments } => (constructor.item().to_string(), arguments)
        )
    }

    fn constructor(pattern: &Pattern) -> (String, &[Pattern]) {
        expect_shape!(
            pattern.item(),
            PatternKind::Constructor { constructor, fields } => (constructor.item().to_string(), fields)
        )
    }

    fn assert_error(source: &str, kind: &ParseErrorKind, column: u32) {
        let error: ParseError = SyntaxTree::parse(source).unwrap_err();
        assert_eq!(error.kind(), kind, "{source}");
        assert_eq!(error.span().start(), SourcePosition::new(1, column), "{source}");
    }

    fn assert_malformed(source: &str, usage: &'static str, column: u32) {
        assert_error(source, &ParseErrorKind::MalformedForm { usage }, column);
    }

    fn assert_expected(source: &str, expected: &'static str, found: FormDescription, column: u32) {
        assert_error(source, &ParseErrorKind::Expected { expected, found }, column);
    }

    #[test]
    fn test_empty_input() {
        assert_eq!(SyntaxTree::parse(""), Ok(SyntaxTree::default()));
        assert_eq!(SyntaxTree::parse("  # nothing here\n"), Ok(SyntaxTree::default()));
    }

    #[test]
    fn test_multiple_definitions_keep_order_and_spans() {
        let tree: SyntaxTree = SyntaxTree::parse("(struct A)\n(enum B)\n(function c () () ())").unwrap();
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
            ("(new-type Uuid String)", named("String")),
            ("(new-type UserId Uuid)", named("Uuid")),
            ("(new-type Nothing ())", TypeReference::Unit),
        ] {
            let declaration: NewTypeDeclaration =
                expect_shape!(parse_one(source), Definition::NewType(declaration) => declaration);
            assert_eq!(declaration.wrapped_type().item(), &expected);
        }
        let declaration: Definition = parse_one("(new-type Uuid String)");
        let name: NewTypeName =
            expect_shape!(declaration, Definition::NewType(declaration) => declaration.name().item().clone());
        assert_eq!(name, NewTypeName::new("Uuid"));
    }

    #[test]
    fn test_malformed_new_types() {
        assert_malformed("(new-type)", NEW_TYPE_USAGE, 1);
        assert_malformed("(new-type A)", NEW_TYPE_USAGE, 1);
        assert_malformed("(new-type A Int32 Int32)", NEW_TYPE_USAGE, 1);
        assert_expected("(new-type 1i32 Int32)", "a new-type name", FormDescription::Literal, 11);
        let lowercase_constructor: ParseErrorKind = ParseErrorKind::NotCapitalized(Symbol::new("value").unwrap());
        assert_error("(new-type A (value Int32))", &lowercase_constructor, 14);
        let lowercase: ParseErrorKind = ParseErrorKind::NotCapitalized(Symbol::new("a").unwrap());
        assert_error("(new-type a Int32)", &lowercase, 11);
        assert_error("(struct new-type)", &ParseErrorKind::ReservedWord(Keyword::NewType), 9);
    }

    #[test]
    fn test_struct_name() {
        assert_eq!(parse_struct("(struct Empty)").name().item(), &StructName::new("Empty"));
    }

    #[test]
    fn test_struct_fields() {
        for (source, expected) in [
            ("(struct Empty)", Vec::new()),
            ("(struct Label (text String))", vec![("text", named("String"))]),
            (
                "(struct P (x Float64) (y ()))",
                vec![("x", named("Float64")), ("y", TypeReference::Unit)],
            ),
        ] {
            let declaration: StructDeclaration = parse_struct(source);
            let actual: Vec<(&str, TypeReference)> = declaration
                .fields()
                .iter()
                .map(|field: &FieldDeclaration| (field.name().item().as_str(), field.declared_type().item().clone()))
                .collect();
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn test_enum_variants() {
        assert_eq!(parse_enum("(enum Never)").variants().len(), 0);
        assert_eq!(parse_enum("(enum One (Only))").variants().len(), 1);
        let declaration: EnumDeclaration =
            parse_enum("(enum Shape (Circle Float64) (Rectangle Float64 Float64) (Point))");
        assert_eq!(declaration.name().item(), &EnumName::new("Shape"));
        let variants: Vec<(&str, usize)> = declaration
            .variants()
            .iter()
            .map(|variant: &VariantDeclaration| (variant.name().item().as_str(), variant.payload_types().len()))
            .collect();
        assert_eq!(variants, vec![("Circle", 1), ("Rectangle", 2), ("Point", 0)]);
        assert_eq!(declaration.variants()[0].payload_types()[0].item(), &named("Float64"));
    }

    #[test]
    fn test_function_parameters() {
        assert_eq!(parse_function("(function f () Int32 1i32)").parameters().len(), 0);
        assert_eq!(parse_function("(function f ((a Int32)) Int32 a)").parameters().len(), 1);
        let function: FunctionDeclaration = parse_function("(function add ((a Int32) (b ())) Point a)");
        assert_eq!(function.name().item(), &FunctionName::new("add"));
        assert_eq!(function.return_type().item(), &named("Point"));
        assert_eq!(function.parameters()[0].name().item(), &VariableName::new("a"));
        assert_eq!(function.parameters()[0].declared_type().item(), &named("Int32"));
        assert_eq!(function.parameters()[1].declared_type().item(), &TypeReference::Unit);
        assert_eq!(variable(function.body()), "a");
    }

    #[test]
    fn test_operator_may_name_a_function() {
        assert_eq!(
            parse_function("(function <= () Int32 1i32)").name().item().as_str(),
            "<="
        );
    }

    #[test]
    fn test_literal_and_variable_expressions() {
        assert_eq!(parse_body("()").item(), &ExpressionKind::Literal(LiteralValue::Unit));
        assert_eq!(parse_body("7u8").item(), &ExpressionKind::Literal(LiteralValue::U8(7)));
        assert_eq!(variable(&parse_body("total")), "total");
    }

    #[test]
    fn test_bare_constructor_means_the_same_as_a_call_without_arguments() {
        for name in ["Red", "Color::Red"] {
            for source in [name.to_string(), format!("({name})")] {
                let expression: Expression = parse_body(&source);
                let (constructor, arguments): (&Spanned<ConstructorName>, &Vec<Expression>) = expect_shape!(
                    expression.item(),
                    ExpressionKind::Construct { constructor, arguments } => (constructor, arguments)
                );
                assert_eq!(constructor.item().to_string(), name);
                assert!(arguments.is_empty());
            }
        }
    }

    #[test]
    fn test_reserved_words_are_not_expressions_or_patterns() {
        let reserved: ParseErrorKind = ParseErrorKind::ReservedWord(Keyword::If);
        assert_error("(function f () Int32 if)", &reserved, 22);
        assert_error("(function f () Int32 (match a (if a)))", &reserved, 32);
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
            assert_error(&source, &ParseErrorKind::ReservedWord(Keyword::If), column);
        }
    }

    #[test]
    fn test_bare_constructor_pattern_means_the_same_as_one_without_fields() {
        let expression: Expression = parse_body("(match c (Red 1i32) ((Color::Red) 1i32) (other 2i32))");
        let arms: &Vec<MatchArm> = expect_shape!(expression.item(), ExpressionKind::Match { arms, .. } => arms);
        assert_eq!(constructor(arms[0].pattern()), ("Red".to_string(), [].as_slice()));
        assert_eq!(
            constructor(arms[1].pattern()),
            ("Color::Red".to_string(), [].as_slice())
        );
    }

    fn field_access(expression: &Expression) -> (&Expression, &str) {
        expect_shape!(
            expression.item(),
            ExpressionKind::FieldAccess { instance, field } => (instance.as_ref(), field.item().as_str())
        )
    }

    #[test]
    fn test_field_access() {
        let expression: Expression = parse_body("point.x");
        let (instance, field): (&Expression, &str) = field_access(&expression);
        assert_eq!((variable(instance), field), ("point", "x"));
    }

    #[test]
    fn test_chained_field_access_nests_to_the_left() {
        // The body starts in column 25.
        let expression: Expression = parse_body("line.start.x");
        let (start, last_field): (&Expression, &str) = field_access(&expression);
        let (line, first_field): (&Expression, &str) = field_access(start);
        assert_eq!((variable(line), first_field, last_field), ("line", "start", "x"));
        let span: fn(u32) -> Span = |end: u32| Span::new(SourcePosition::new(1, 25), SourcePosition::new(1, end));
        assert_eq!(
            [line.span(), start.span(), expression.span()],
            [span(29), span(35), span(37)]
        );
    }

    #[test]
    fn test_field_access_errors() {
        let capitalized: ParseErrorKind = ParseErrorKind::Capitalized(Symbol::new("B").unwrap());
        assert_error("(function f () Int32 a.B)", &capitalized, 24);
        assert_error(
            "(function f () Int32 a.if)",
            &ParseErrorKind::ReservedWord(Keyword::If),
            24,
        );
        let qualified: ParseErrorKind = ParseErrorKind::QualifiedName(Symbol::new("A::B").unwrap());
        assert_error("(function f () Int32 a.A::B)", &qualified, 24);
        assert_error("(function f () Int32 A::B.x)", &qualified, 22);
        assert_error(
            "(function f () Int32 Color.x)",
            &ParseErrorKind::Capitalized(Symbol::new("Color").unwrap()),
            22,
        );
        assert_error(
            "(function f () Int32 if.x)",
            &ParseErrorKind::ReservedWord(Keyword::If),
            22,
        );
        assert_expected(
            "(function f () Int32 (a.b c))",
            "a function or constructor name",
            FormDescription::FieldAccess,
            23,
        );
        assert_expected(
            "(function f () Int32 (match a (a.b a)))",
            "a pattern",
            FormDescription::FieldAccess,
            32,
        );
        assert_expected(
            "(function a.b () Int32 a)",
            "a function name",
            FormDescription::FieldAccess,
            11,
        );
        let detached: ParseErrorKind = ParseErrorKind::InvalidName(".x".into());
        assert_error("(function f () Int32 (g).x)", &detached, 25);
        assert_error("(function f () Int32 (g a .x))", &detached, 27);
    }

    fn assert_nesting_error(source: &str, limit: NestingLimit, column: u32) {
        let error: ParseError = SyntaxTree::parse_with_limit(source, limit).unwrap_err();
        assert_eq!(
            error.kind(),
            &ParseErrorKind::NestingTooDeep { maximum: limit },
            "{source}"
        );
        assert_eq!(error.span().start(), SourcePosition::new(1, column), "{source}");
    }

    #[test]
    fn test_nesting_limit_applies_to_lists_and_field_chains() {
        let limit: NestingLimit = NestingLimit::new(3);
        for source in ["(function f () Int32 (g (h x)))", "(function f () Int32 a.b.c.d)"] {
            assert!(SyntaxTree::parse_with_limit(source, limit).is_ok(), "{source}");
        }
        assert_nesting_error("(function f () Int32 (g (h (i x))))", limit, 28);
        assert_nesting_error("(function f () Int32 a.b.c.d.e)", limit, 22);
    }

    #[test]
    fn test_calls() {
        assert_eq!(call(&parse_body("(f)")), ("f", [].as_slice()));
        assert_eq!(call(&parse_body("(sqrt x)")).1.len(), 1);
        let sum: Expression = parse_body("(+ a (* b c) ())");
        let (function, arguments): (&str, &[Expression]) = call(&sum);
        assert_eq!(function, "+");
        assert_eq!(arguments.len(), 3);
        assert_eq!(call(&arguments[1]).0, "*");
    }

    #[test]
    fn test_constructions() {
        assert_eq!(
            construction(&parse_body("(Empty)")),
            ("Empty".to_string(), [].as_slice())
        );
        assert_eq!(construction(&parse_body("(Shape::Point)")).0, "Shape::Point");
        assert_eq!(construction(&parse_body("(Pair a b)")).1.len(), 2);
    }

    fn applied(type_reference: &TypeReference) -> (&str, Vec<&TypeReference>) {
        expect_shape!(
            type_reference,
            TypeReference::Applied { constructor, arguments } => (
                constructor.as_str(),
                arguments.iter().map(|argument| argument.item()).collect()
            )
        )
    }

    #[test]
    fn test_applied_types_with_one_and_many_arguments_and_nesting() {
        let declaration: StructDeclaration = parse_struct("(struct A (x (List Int32)) (y (Map String (Set ()))))");
        let (constructor, arguments): (&str, Vec<&TypeReference>) =
            applied(declaration.fields()[0].declared_type().item());
        assert_eq!((constructor, arguments), ("List", vec![&named("Int32")]));
        let (constructor, arguments): (&str, Vec<&TypeReference>) =
            applied(declaration.fields()[1].declared_type().item());
        assert_eq!(constructor, "Map");
        assert_eq!(arguments[0], &named("String"));
        assert_eq!(applied(arguments[1]), ("Set", vec![&TypeReference::Unit]));
    }

    #[test]
    fn test_malformed_applied_types() {
        assert_malformed("(struct A (x (List)))", APPLIED_TYPE_USAGE, 14);
        assert_expected(
            "(struct A (x (List 1i32)))",
            "a type name",
            FormDescription::Literal,
            20,
        );
        assert_error(
            "(struct A (x (list Int32)))",
            &ParseErrorKind::NotCapitalized(Symbol::new("list").unwrap()),
            15,
        );
        assert_error(
            "(struct A (x (Shape::Circle Int32)))",
            &ParseErrorKind::QualifiedName(Symbol::new("Shape::Circle").unwrap()),
            15,
        );
    }

    #[test]
    fn test_empty_collections() {
        let expression: Expression = parse_body("(empty (List Int32))");
        let collection_type: &Spanned<TypeReference> =
            expect_shape!(expression.item(), ExpressionKind::Empty { collection_type } => collection_type);
        assert_eq!(applied(collection_type.item()), ("List", vec![&named("Int32")]));
        assert_malformed("(function f () Int32 (empty))", EMPTY_USAGE, 22);
        assert_malformed("(function f () Int32 (empty (List Int32) 1i32))", EMPTY_USAGE, 22);
        assert_error(
            "(function f () Int32 empty)",
            &ParseErrorKind::ReservedWord(Keyword::Empty),
            22,
        );
        assert_expected(
            "(function f () Int32 (empty 1i32))",
            "a type name",
            FormDescription::Literal,
            29,
        );
    }

    #[test]
    fn test_none_needs_an_element_type() {
        let expression: Expression = parse_body("(Option::None Float64)");
        let element_type: &Spanned<TypeReference> =
            expect_shape!(expression.item(), ExpressionKind::EmptyOption { element_type } => element_type);
        assert_eq!(element_type.item(), &named("Float64"));
        assert_malformed("(function f () Int32 Option::None)", NONE_USAGE, 22);
        assert_malformed("(function f () Int32 (Option::None))", NONE_USAGE, 23);
        assert_malformed("(function f () Int32 (Option::None Int32 Int32))", NONE_USAGE, 23);
        assert_expected(
            "(function f () Int32 (Option::None 1i32))",
            "a type name",
            FormDescription::Literal,
            36,
        );
    }

    #[test]
    fn test_some_is_an_ordinary_constructor_and_none_is_an_ordinary_pattern() {
        let expression: Expression = parse_body("(Option::Some 1i32)");
        assert_eq!(construction(&expression).0, "Option::Some");
        let matched: Expression = parse_body("(match x ((Option::Some y) y) (Option::None 0i32))");
        let arms: &Vec<MatchArm> = expect_shape!(matched.item(), ExpressionKind::Match { arms, .. } => arms);
        assert_eq!(constructor(arms[0].pattern()).0, "Option::Some");
        assert_eq!(
            constructor(arms[1].pattern()),
            ("Option::None".to_string(), [].as_slice())
        );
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
            let kind: ParseErrorKind = ParseErrorKind::NotCapitalized(Symbol::new(name).unwrap());
            assert_error(source, &kind, column);
        }
    }

    #[test]
    fn test_names_that_must_not_be_capitalized() {
        for (source, column) in [
            ("(struct A (B Int32))", 12),
            ("(function B () Int32 a)", 11),
            ("(function f ((B Int32)) Int32 a)", 15),
            ("(function f () Int32 (let ((B a)) a))", 29),
        ] {
            let kind: ParseErrorKind = ParseErrorKind::Capitalized(Symbol::new("B").unwrap());
            assert_error(source, &kind, column);
        }
    }

    #[test]
    fn test_let_bindings() {
        for (source, expected) in [
            ("(let () z)", Vec::new()),
            ("(let ((a x)) z)", vec![("a", "x")]),
            ("(let ((a x) (b a)) z)", vec![("a", "x"), ("b", "a")]),
        ] {
            let expression: Expression = parse_body(source);
            let (bindings, body): (&Vec<LetBinding>, &Expression) =
                expect_shape!(expression.item(), ExpressionKind::Let { bindings, body } => (bindings, body));
            let actual: Vec<(&str, &str)> = bindings
                .iter()
                .map(|binding: &LetBinding| (binding.name().item().as_str(), variable(binding.value())))
                .collect();
            assert_eq!(actual, expected);
            assert_eq!(variable(body), "z");
        }
    }

    #[test]
    fn test_if() {
        let expression: Expression = parse_body("(if c a b)");
        let operands: [&str; 3] = expect_shape!(
            expression.item(),
            ExpressionKind::If { condition, consequent, alternative }
                => [variable(condition), variable(consequent), variable(alternative)]
        );
        assert_eq!(operands, ["c", "a", "b"]);
    }

    #[test]
    fn test_match_arm_counts() {
        for (source, expected) in [("(match s)", 0), ("(match s (x x))", 1), ("(match s ((A) a) (x x))", 2)] {
            let expression: Expression = parse_body(source);
            let (scrutinee, arms): (&Expression, &Vec<MatchArm>) =
                expect_shape!(expression.item(), ExpressionKind::Match { scrutinee, arms } => (scrutinee, arms));
            assert_eq!(variable(scrutinee), "s");
            assert_eq!(arms.len(), expected);
        }
    }

    #[test]
    fn test_nested_patterns() {
        let expression: Expression = parse_body("(match id ((UserId (Uuid raw_str) (Shape::Point)) raw_str))");
        let arms: &Vec<MatchArm> = expect_shape!(expression.item(), ExpressionKind::Match { arms, .. } => arms);
        let (outer, fields): (String, &[Pattern]) = constructor(arms[0].pattern());
        assert_eq!(outer, "UserId");
        let (inner, inner_fields): (String, &[Pattern]) = constructor(&fields[0]);
        assert_eq!(inner, "Uuid");
        assert_eq!(
            inner_fields[0].item(),
            &PatternKind::Binding(VariableName::new("raw_str"))
        );
        assert_eq!(constructor(&fields[1]), ("Shape::Point".to_string(), [].as_slice()));
        assert_eq!(variable(arms[0].body()), "raw_str");
    }

    #[test]
    fn test_non_definitions_at_top_level() {
        assert_expected("x", DEFINITION, FormDescription::Name, 1);
        assert_expected("1i32", DEFINITION, FormDescription::Literal, 1);
        assert_expected("()", DEFINITION, FormDescription::Unit, 1);
        assert_expected("(foo)", DEFINITION, FormDescription::Name, 2);
        assert_expected("(if a b c)", DEFINITION, FormDescription::ReservedWord, 2);
        assert_expected("((struct A))", DEFINITION, FormDescription::List, 2);
    }

    #[test]
    fn test_malformed_definitions() {
        assert_malformed("(struct)", STRUCT_USAGE, 1);
        assert_malformed("(struct A x)", FIELD_USAGE, 11);
        assert_malformed("(struct A ())", FIELD_USAGE, 11);
        assert_malformed("(struct A (Int32))", FIELD_USAGE, 11);
        assert_malformed("(struct A (x Int32 Int32))", FIELD_USAGE, 11);
        assert_malformed("(enum)", ENUM_USAGE, 1);
        assert_malformed("(enum A B)", VARIANT_USAGE, 9);
        assert_malformed("(enum A ())", VARIANT_USAGE, 9);
        assert_malformed("(function f () Int32)", FUNCTION_USAGE, 1);
        assert_malformed("(function f () Int32 a b)", FUNCTION_USAGE, 1);
        assert_malformed("(function f x Int32 a)", FUNCTION_USAGE, 13);
        assert_malformed("(function f (x) Int32 a)", PARAMETER_USAGE, 14);
        assert_malformed("(function f ((x)) Int32 a)", PARAMETER_USAGE, 14);
        assert_malformed("(function-host)", HOST_FUNCTION_USAGE, 1);
        assert_malformed("(function-host f ())", HOST_FUNCTION_USAGE, 1);
        assert_malformed("(function-host f () Int32 a)", HOST_FUNCTION_USAGE, 1);
        assert_malformed("(function-host f x Int32)", HOST_FUNCTION_USAGE, 18);
        assert_malformed("(function-host f (x) Int32)", PARAMETER_USAGE, 19);
    }

    fn parse_host_function(source: &str) -> HostFunctionDeclaration {
        expect_shape!(parse_one(source), Definition::HostFunction(function) => function)
    }

    #[test]
    fn test_host_function_with_zero_one_and_many_parameters() {
        let none: HostFunctionDeclaration = parse_host_function("(function-host now () Float64)");
        assert_eq!(none.name().item(), &FunctionName::new("now"));
        assert_eq!(none.return_type().item(), &named("Float64"));
        assert!(none.parameters().is_empty());
        let one: HostFunctionDeclaration = parse_host_function("(function-host abs ((x Float64)) Float64)");
        assert_eq!(one.parameters().len(), 1);
        assert_eq!(one.parameters()[0].name().item(), &VariableName::new("x"));
        let many: HostFunctionDeclaration =
            parse_host_function("(function-host path ((x Float64) (y Float64) (flag ())) (List Float64))");
        assert_eq!(many.parameters().len(), 3);
        assert_eq!(many.parameters()[2].declared_type().item(), &TypeReference::Unit);
    }

    #[test]
    fn test_host_function_name_errors() {
        assert_error(
            "(function-host A () Int32)",
            &ParseErrorKind::Capitalized(Symbol::new("A").unwrap()),
            16,
        );
        assert_error(
            "(function-host if () Int32)",
            &ParseErrorKind::ReservedWord(Keyword::If),
            16,
        );
    }

    #[test]
    fn test_host_function_return_type_errors() {
        assert_expected("(function-host f () 1i32)", "a type name", FormDescription::Literal, 21);
    }

    #[test]
    fn test_host_function_keyword_is_reserved() {
        assert_error(
            "(function f () Int32 function-host)",
            &ParseErrorKind::ReservedWord(Keyword::FunctionHost),
            22,
        );
    }

    #[test]
    fn test_malformed_expressions() {
        // The body starts in column 22.
        let cases: [(&str, &str, u32); 8] = [
            ("(let ())", LET_USAGE, 0),
            ("(let x x)", LET_USAGE, 5),
            ("(let (x) x)", BINDING_USAGE, 6),
            ("(if a b)", IF_USAGE, 0),
            ("(if a b c d)", IF_USAGE, 0),
            ("(match)", MATCH_USAGE, 0),
            ("(match x y)", ARM_USAGE, 9),
            ("(match x (y))", ARM_USAGE, 9),
        ];
        for (body, usage, offset) in cases {
            assert_malformed(&format!("(function f () Int32 {body})"), usage, 22 + offset);
        }
    }

    #[test]
    fn test_misplaced_forms() {
        assert_expected("(struct 1i32)", "a struct name", FormDescription::Literal, 9);
        assert_expected("(struct A (1i32 Int32))", "a field name", FormDescription::Literal, 12);
        assert_expected(
            "(struct A (x (1i32 Int32)))",
            "a type name",
            FormDescription::Literal,
            15,
        );
        assert_expected("(enum A (B 1i32))", "a type name", FormDescription::Literal, 12);
        assert_expected(
            "(function f ((a 1i32)) Int32 a)",
            "a type name",
            FormDescription::Literal,
            17,
        );
        assert_expected("(enum (A))", "an enum name", FormDescription::List, 7);
        assert_expected("(enum A (1i32))", "a variant name", FormDescription::Literal, 10);
        assert_expected("(function () () Int32 a)", "a function name", FormDescription::Unit, 11);
        assert_expected(
            "(function f ((1i32 Int32)) Int32 a)",
            "a parameter name",
            FormDescription::Literal,
            15,
        );
        assert_expected("(function f () 1i32 a)", "a type name", FormDescription::Literal, 16);
        assert_expected(
            "(function f () Int32 (1i32))",
            "a function or constructor name",
            FormDescription::Literal,
            23,
        );
        assert_expected(
            "(function f () Int32 ((g) a))",
            "a function or constructor name",
            FormDescription::List,
            23,
        );
        assert_expected(
            "(function f () Int32 (let ((1i32 a)) a))",
            "a variable name",
            FormDescription::Literal,
            29,
        );
        assert_expected(
            "(function f () Int32 (match a (1i32 a)))",
            "a pattern",
            FormDescription::Literal,
            32,
        );
        assert_expected(
            "(function f () Int32 (match a (() a)))",
            "a pattern",
            FormDescription::Unit,
            32,
        );
        assert_expected(
            "(function f () Int32 (match a ((1i32) a)))",
            "a constructor name",
            FormDescription::Literal,
            33,
        );
    }

    #[test]
    fn test_reserved_words() {
        for (source, keyword, column) in [
            ("(struct if)", Keyword::If, 9),
            ("(function f () match a)", Keyword::Match, 16),
            ("(function f () Int32 let)", Keyword::Let, 22),
            ("(function f () Int32 (function))", Keyword::Function, 23),
            ("(function f () Int32 (match a (enum a)))", Keyword::Enum, 32),
            ("(function f () Int32 (match a ((struct) a)))", Keyword::Struct, 33),
        ] {
            assert_error(source, &ParseErrorKind::ReservedWord(keyword), column);
        }
    }

    #[test]
    fn test_qualified_names_where_unqualified_required() {
        for (source, column) in [("(struct A::B)", 9), ("(function f () A::B a)", 16)] {
            let kind: ParseErrorKind = ParseErrorKind::QualifiedName(Symbol::new("A::B").unwrap());
            assert_error(source, &kind, column);
        }
    }

    #[test]
    fn test_truncated_and_damaged_source_never_panics() {
        let source: &str = "(struct P (x Float64)) # é\n(enum E (A Int32) (B))\n\
                            (function f ((p P)) Int32 (let ((c '\\u{41}') (s \"é\\n\")) (match p ((P x) (if true -1i32 2i32)))))";
        assert_eq!(SyntaxTree::parse(source).unwrap().definitions().len(), 3);
        let boundaries: Vec<usize> = source.char_indices().map(|(index, _)| index).collect();
        for &boundary in &boundaries {
            let (head, tail): (&str, &str) = source.split_at(boundary);
            let _parsed_prefix: Result<SyntaxTree, ParseError> = SyntaxTree::parse(head);
            let _parsed_suffix: Result<SyntaxTree, ParseError> = SyntaxTree::parse(tail);
            for inserted in ["(", ")", "\"", "'", "\\", "#", ":", " 1 "] {
                let _parsed_damaged: Result<SyntaxTree, ParseError> =
                    SyntaxTree::parse(&format!("{head}{inserted}{tail}"));
            }
        }
    }
}

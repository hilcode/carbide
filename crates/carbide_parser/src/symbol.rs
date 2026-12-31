use crate::error::ParseError;
use crate::error::ParseErrorKind;
use crate::span::Spanned;
use crate::syntax::CalleeName;
use crate::syntax::ConstructorName;
use crate::syntax::QualifiedVariant;
use carbide_types::CollectionFunction;
use carbide_types::EnumName;
use carbide_types::Keyword;
use carbide_types::NameError;
use carbide_types::NameRule;
use carbide_types::Span;
use carbide_types::SpecialForm;
use carbide_types::TypeConstructor;
use carbide_types::TypeName;
use carbide_types::VariantName;
use smol_str::SmolStr;
use std::fmt::Display;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;

pub(crate) const QUALIFIER_SEPARATOR: &str = "::";

/// A well-formed word whose meaning is not yet resolved. Types and constructors start with an
/// uppercase or titlecase letter and nothing else does. The only qualified form is that of an enum
/// constructor, such as `Shape::Circle`. The word is held in Unicode normalization form C, so that
/// the different ways of encoding the same text make the same name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Symbol(Spelling);

/// The two shapes that a symbol may have.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Spelling {
    Plain(SmolStr),
    Qualified(QualifiedVariant),
    Builtin(QualifiedBuiltin),
}

/// A built-in function that is qualified by the type that it works on, such as `List::size`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum QualifiedBuiltin {
    Function(CollectionFunction),
    Form(SpecialForm),
}

impl Symbol {
    pub(crate) fn new(text: &str) -> Result<Self, NameError> {
        if let Some(builtin) = Self::qualified_builtin(text) {
            return Ok(Self(Spelling::Builtin(builtin)));
        }
        let spelling: Spelling = match text.split_once(QUALIFIER_SEPARATOR) {
            Some((qualifier, name)) if Self::has_functions(qualifier) && !NameRule::is_capitalized(name) => {
                return Err(NameError::UnknownBuiltin(text.into()));
            }
            Some((qualifier, name)) => Spelling::Qualified(QualifiedVariant::new(
                EnumName::new(qualifier)?,
                VariantName::new(name)?,
            )),
            None => Spelling::Plain(NameRule::Word.normalized(text)?),
        };
        Ok(Self(spelling))
    }

    /// The built-in function that `text` names with its type, if it does.
    fn qualified_builtin(text: &str) -> Option<QualifiedBuiltin> {
        if !text.contains(QUALIFIER_SEPARATOR) {
            return None;
        }
        CollectionFunction::from_name(text)
            .map(QualifiedBuiltin::Function)
            .or_else(|| SpecialForm::from_name(text).map(QualifiedBuiltin::Form))
    }

    /// Whether `qualifier` names a built-in type that has built-in functions.
    fn has_functions(qualifier: &str) -> bool {
        TypeConstructor::from_name(qualifier).is_some_and(TypeConstructor::has_functions)
    }

    /// The form that this word is the head of, if it is one with rules of its own.
    pub(crate) fn special_form(&self) -> Option<SpecialForm> {
        match &self.0 {
            Spelling::Plain(word) => SpecialForm::from_name(word),
            Spelling::Builtin(QualifiedBuiltin::Form(form)) => Some(*form),
            Spelling::Builtin(QualifiedBuiltin::Function(_)) | Spelling::Qualified(_) => None,
        }
    }

    /// The function that this word names.
    pub(crate) fn into_callee_name(self) -> Result<CalleeName, ParseErrorKind> {
        match self.0 {
            Spelling::Builtin(QualifiedBuiltin::Function(function)) => Ok(CalleeName::Collection(function)),
            spelling => Self(spelling).into_name().map(CalleeName::Unqualified),
        }
    }

    /// The symbol that `text` spells, for tests that know it to be well-formed.
    #[cfg(test)]
    pub(crate) fn of(text: &str) -> Self {
        Self::new(text).unwrap()
    }

    /// Turns this word into a name of a particular kind, if it is unqualified and satisfies the rules for that kind.
    pub(crate) fn into_name<Name: TryFrom<SmolStr, Error = NameError>>(self) -> Result<Name, ParseErrorKind> {
        match self.0 {
            Spelling::Plain(word) => Ok(Name::try_from(word)?),
            Spelling::Qualified(variant) => Err(ParseErrorKind::QualifiedName(variant)),
            Spelling::Builtin(builtin) => Err(ParseErrorKind::BuiltinAsName(builtin.to_string())),
        }
    }

    /// The constructor that this word names, if it is capitalized.
    pub(crate) fn into_constructor_name(self) -> Result<ConstructorName, NameError> {
        Ok(match self.0 {
            Spelling::Plain(word) => ConstructorName::Type(TypeName::new(word)?),
            Spelling::Qualified(variant) => ConstructorName::Variant(variant),
            Spelling::Builtin(builtin) => return Err(NameError::NotCapitalized(builtin.to_string().into())),
        })
    }

    /// Whether this is the name of a type or constructor.
    pub(crate) fn is_capitalized(&self) -> bool {
        match &self.0 {
            Spelling::Plain(word) => NameRule::is_capitalized(word),
            Spelling::Qualified(_) => true,
            Spelling::Builtin(_) => false,
        }
    }

    pub(crate) fn keyword(&self) -> Option<Keyword> {
        match &self.0 {
            Spelling::Plain(word) => Keyword::from_text(word),
            Spelling::Qualified(_) | Spelling::Builtin(_) => None,
        }
    }
}

#[cfg(test)]
impl Display for Symbol {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        match &self.0 {
            Spelling::Plain(word) => word.fmt(formatter),
            Spelling::Qualified(variant) => variant.fmt(formatter),
            Spelling::Builtin(builtin) => builtin.fmt(formatter),
        }
    }
}

impl Display for QualifiedBuiltin {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        match self {
            Self::Function(function) => function.fmt(formatter),
            Self::Form(form) => form.fmt(formatter),
        }
    }
}

/// A symbol where either a constructor or a plain name may stand.
pub(crate) enum NameOrConstructor<Name> {
    Name(Spanned<Name>),
    Constructor(Spanned<ConstructorName>),
}

impl Spanned<Symbol> {
    pub(crate) fn constructor_name(self) -> Result<Spanned<ConstructorName>, ParseError> {
        let span: Span = self.span();
        let name: ConstructorName = self
            .into_item()
            .into_constructor_name()
            .map_err(|error: NameError| ParseErrorKind::Name(error).at(span))?;
        Ok(Spanned::new(name, span))
    }

    /// The name of anything other than an enum constructor.
    pub(crate) fn unqualified_name<Name: TryFrom<SmolStr, Error = NameError>>(
        self,
    ) -> Result<Spanned<Name>, ParseError> {
        let span: Span = self.span();
        let name: Name = self
            .into_item()
            .into_name()
            .map_err(|kind: ParseErrorKind| kind.at(span))?;
        Ok(Spanned::new(name, span))
    }

    /// A constructor if the symbol is capitalized and otherwise the function that it names.
    pub(crate) fn callee_or_constructor(self) -> Result<NameOrConstructor<CalleeName>, ParseError> {
        if self.item().is_capitalized() {
            return self.constructor_name().map(NameOrConstructor::Constructor);
        }
        self.callee_name().map(NameOrConstructor::Name)
    }

    /// The name of a function, which may be a built-in one that is qualified by its type.
    pub(crate) fn callee_name(self) -> Result<Spanned<CalleeName>, ParseError> {
        let span: Span = self.span();
        let name: CalleeName = self
            .into_item()
            .into_callee_name()
            .map_err(|kind: ParseErrorKind| kind.at(span))?;
        Ok(Spanned::new(name, span))
    }

    /// A constructor if the symbol is capitalized and otherwise a plain name.
    pub(crate) fn name_or_constructor<Name: TryFrom<SmolStr, Error = NameError>>(
        self,
    ) -> Result<NameOrConstructor<Name>, ParseError> {
        if self.item().is_capitalized() {
            self.constructor_name().map(NameOrConstructor::Constructor)
        } else {
            self.unqualified_name().map(NameOrConstructor::Name)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Symbol;
    use crate::syntax::ConstructorName;
    use crate::syntax::QualifiedVariant;
    use carbide_types::EnumName;
    use carbide_types::Keyword;
    use carbide_types::NameError;
    use carbide_types::TypeName;
    use carbide_types::VariantName;

    #[test]
    fn test_valid_symbols() {
        for text in [
            "x",
            "Point2D",
            "function-target",
            "+",
            "<=",
            "raw_str",
            "Shape::Circle",
            "é",
        ] {
            let symbol: Symbol = Symbol::new(text).unwrap();
            assert_eq!(symbol.to_string(), text);
        }
    }

    #[test]
    fn test_invalid_words() {
        for text in [
            "", ":", "a:b", "a.b", "[x]", ";", "\u{301}a", "\u{BD}", "=\u{338}", "1\u{301}",
        ] {
            assert!(Symbol::new(text).is_err(), "{text}");
        }
    }

    #[test]
    fn test_invalid_qualified_symbols() {
        let not_capitalized: fn(&str) -> NameError = |name: &str| NameError::NotCapitalized(name.into());
        let cases: [(&str, NameError); 6] = [
            ("::", NameError::Empty),
            ("Shape::", NameError::Empty),
            ("::Circle", NameError::Empty),
            ("shape::Circle", not_capitalized("shape")),
            ("Shape::circle", not_capitalized("circle")),
            (
                "A::B::C",
                NameError::InvalidCharacter {
                    name: "B::C".into(),
                    character: ':',
                },
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(Symbol::new(text), Err(expected), "{text}");
        }
    }

    #[test]
    fn test_built_in_functions_are_qualified_by_their_type() {
        for text in ["List::size", "Map::insert", "Set::insert", "List::map", "Map::fold"] {
            let symbol: Symbol = Symbol::of(text);
            assert_eq!(symbol.to_string(), text);
            assert!(!symbol.is_capitalized(), "{text}");
        }
        for text in ["List::insert", "Map::first", "Set::get"] {
            assert_eq!(Symbol::new(text), Err(NameError::UnknownBuiltin(text.into())), "{text}");
        }
    }

    #[test]
    fn test_names_may_contain_combining_marks() {
        for text in ["q\u{301}", "\u{915}\u{94D}\u{937}"] {
            assert_eq!(Symbol::of(text).to_string(), text);
        }
    }

    #[test]
    fn test_encodings_of_the_same_text_make_the_same_name() {
        assert_eq!(Symbol::new("caf\u{65}\u{301}"), Symbol::new("caf\u{E9}"));
        assert_eq!(Symbol::of("E\u{301}::E\u{301}").to_string(), "\u{C9}::\u{C9}");
    }

    #[test]
    fn test_capitalization() {
        for text in ["Shape", "Int32", "Shape::Circle", "Émile"] {
            assert!(Symbol::new(text).unwrap().is_capitalized(), "{text}");
        }
        for text in ["shape", "_", "_Shape", "+", "é"] {
            assert!(!Symbol::new(text).unwrap().is_capitalized(), "{text}");
        }
    }

    #[test]
    fn test_keywords() {
        assert_eq!(
            Symbol::new("function-host").unwrap().keyword(),
            Some(Keyword::FunctionHost)
        );
        assert_eq!(Symbol::new("iffy").unwrap().keyword(), None);
    }

    #[test]
    fn test_constructor_names() {
        for text in ["Circle", "Shape::Circle"] {
            let name: ConstructorName = Symbol::of(text).into_constructor_name().unwrap();
            assert_eq!(name.to_string(), text);
        }
        assert_eq!(
            Symbol::of("Circle").into_constructor_name(),
            Ok(ConstructorName::Type(TypeName::new("Circle").unwrap()))
        );
        assert_eq!(
            Symbol::of("Option::Some").into_constructor_name(),
            Ok(ConstructorName::Variant(QualifiedVariant::new(
                EnumName::new("Option").unwrap(),
                VariantName::new("Some").unwrap(),
            )))
        );
        for text in ["circle", "List::size", "List::map"] {
            assert_eq!(
                Symbol::of(text).into_constructor_name(),
                Err(NameError::NotCapitalized(text.into()))
            );
        }
    }
}

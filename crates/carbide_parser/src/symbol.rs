use crate::error::ParseErrorKind;
use smol_str::SmolStr;
use std::fmt::Display;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;

const QUALIFIER_SEPARATOR: &str = "::";
const NAME_PUNCTUATION: &str = "_-+*/%<>=!?";

/// A word that introduces a built-in form and therefore cannot name anything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keyword {
    NewType,
    Struct,
    Enum,
    Function,
    FunctionHost,
    Let,
    If,
    Match,
    Empty,
}

impl Keyword {
    const ALL: [Self; 9] = [
        Self::NewType,
        Self::Struct,
        Self::Enum,
        Self::Function,
        Self::FunctionHost,
        Self::Let,
        Self::If,
        Self::Match,
        Self::Empty,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NewType => "new-type",
            Self::Struct => "struct",
            Self::Enum => "enum",
            Self::Function => "function",
            Self::FunctionHost => "function-host",
            Self::Let => "let",
            Self::If => "if",
            Self::Match => "match",
            Self::Empty => "empty",
        }
    }
}

impl Display for Keyword {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        formatter.write_str(self.as_str())
    }
}

/// A well-formed word whose meaning is not yet resolved. Types and constructors start with an
/// uppercase letter and nothing else does. The only qualified form is that of an enum
/// constructor, such as `Shape::Circle`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Symbol(SmolStr);

impl Symbol {
    fn starts_uppercase(text: &str) -> bool {
        text.starts_with(char::is_uppercase)
    }

    pub(crate) fn new(text: &str) -> Result<Self, ParseErrorKind> {
        let is_well_formed: bool = match text.split_once(QUALIFIER_SEPARATOR) {
            Some((qualifier, name)) => [qualifier, name]
                .into_iter()
                .all(|segment: &str| Self::is_segment(segment) && Self::starts_uppercase(segment)),
            None => Self::is_segment(text),
        };
        if is_well_formed {
            Ok(Self(SmolStr::new(text)))
        } else {
            Err(ParseErrorKind::InvalidName(SmolStr::new(text)))
        }
    }

    fn is_segment(segment: &str) -> bool {
        !segment.is_empty()
            && segment
                .chars()
                .all(|character: char| character.is_alphanumeric() || NAME_PUNCTUATION.contains(character))
    }

    #[cfg(test)]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// The two parts of a qualified symbol such as `Shape::Circle`, or the symbol itself if it is not qualified.
    pub(crate) fn split_qualified(&self) -> Option<(Self, Self)> {
        // Both parts were checked to be well-formed segments when this symbol was made.
        let (qualifier, name): (&str, &str) = self.0.split_once(QUALIFIER_SEPARATOR)?;
        Some((Self(SmolStr::new(qualifier)), Self(SmolStr::new(name))))
    }

    /// Whether this symbol is written exactly as `text`.
    pub(crate) fn is_written_as(&self, text: &str) -> bool {
        self.0 == text
    }

    /// Turns this word into a name of another kind.
    pub(crate) fn into_name<Name: From<SmolStr>>(self) -> Name {
        Name::from(self.0)
    }

    #[must_use]
    pub fn is_qualified(&self) -> bool {
        self.0.contains(QUALIFIER_SEPARATOR)
    }

    /// Whether this is the name of a type or constructor.
    #[must_use]
    pub fn is_capitalized(&self) -> bool {
        Self::starts_uppercase(&self.0)
    }

    #[must_use]
    pub fn keyword(&self) -> Option<Keyword> {
        Keyword::ALL
            .into_iter()
            .find(|keyword: &Keyword| keyword.as_str() == self.0.as_str())
    }
}

impl Display for Symbol {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        self.0.fmt(formatter)
    }
}

#[cfg(test)]
mod tests {
    use super::Keyword;
    use super::Symbol;
    use crate::error::ParseErrorKind;
    use smol_str::SmolStr;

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
            assert_eq!(symbol.as_str(), text);
            assert_eq!(symbol.to_string(), text);
        }
    }

    #[test]
    fn test_invalid_symbols() {
        for text in [
            "",
            ":",
            "::",
            "Shape:",
            "Shape::",
            "::Circle",
            "a:b",
            "shape::Circle",
            "Shape::circle",
            "A::B::C",
            "a.b",
            "[x]",
            ";",
        ] {
            assert_eq!(Symbol::new(text), Err(ParseErrorKind::InvalidName(SmolStr::new(text))));
        }
    }

    #[test]
    fn test_qualification() {
        assert!(Symbol::new("Shape::Circle").unwrap().is_qualified());
        assert!(!Symbol::new("Shape").unwrap().is_qualified());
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
        for keyword in Keyword::ALL {
            assert_eq!(Symbol::new(keyword.as_str()).unwrap().keyword(), Some(keyword));
            assert_eq!(keyword.to_string(), keyword.as_str());
        }
        assert_eq!(Symbol::new("iffy").unwrap().keyword(), None);
    }
}

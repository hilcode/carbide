use crate::error::NameError;
pub use smol_str::SmolStr;
use unicode_ident::is_xid_continue;
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// The words of the syntax, which cannot be used as names.
const KEYWORDS: [&str; 10] = [
    "new-type",
    "struct",
    "enum",
    "function",
    "function-host",
    "let",
    "if",
    "match",
    "true",
    "false",
];

/// The characters that a name may consist of, besides those that may continue a Unicode identifier.
const NAME_SYMBOLS: &str = "_-+*/%<>=!?";

/// What the text of a name must satisfy, depending on what it names. Whether a name is already taken, by a
/// built-in definition or by another one of the program, is not a property of its text and is not checked here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameRule {
    /// Any type, including the built-in ones: capitalized, or `()`.
    Type,
    /// A type that a program defines, or an enum variant: capitalized.
    Capitalized,
    /// A struct field, variable, or function: not capitalized, and not a keyword.
    Uncapitalized,
}

impl NameRule {
    /// The name that `text` spells, in Unicode normalization form C, so that the different ways of encoding the
    /// same text make the same name.
    ///
    /// # Errors
    ///
    /// If the name breaks this rule.
    pub fn normalized(self, text: &str) -> Result<SmolStr, NameError> {
        let name: SmolStr = text.nfc().collect();
        self.check(&name)?;
        Ok(name)
    }

    fn check(self, name: &str) -> Result<(), NameError> {
        if self == Self::Type && name == "()" {
            return Ok(());
        }
        Self::check_word(name)?;
        match self {
            Self::Type | Self::Capitalized => Self::check_capitalized(name),
            Self::Uncapitalized => Self::check_uncapitalized_non_keyword(name),
        }
    }

    /// Checks that the source text `name` would be read as a name, and not as something else or as several words.
    /// Only an ASCII digit, optionally after a sign, makes a word a number.
    fn check_word(name: &str) -> Result<(), NameError> {
        if name.is_empty() {
            return Err(NameError::Empty);
        }
        if name
            .strip_prefix(['+', '-'])
            .unwrap_or(name)
            .starts_with(|first: char| first.is_ascii_digit())
        {
            return Err(NameError::Number(SmolStr::new(name)));
        }
        // A combining mark at the start would attach to whatever precedes the name.
        let leading_mark: Option<char> = name.chars().next().filter(|&first| is_combining_mark(first));
        let invalid: Option<char> = leading_mark.or_else(|| {
            name.chars()
                .find(|&character| !(is_xid_continue(character) || NAME_SYMBOLS.contains(character)))
        });
        match invalid {
            Some(character) => Err(NameError::InvalidCharacter {
                name: SmolStr::new(name),
                character,
            }),
            None => Ok(()),
        }
    }

    #[must_use]
    fn is_capitalized(name: &str) -> bool {
        name.starts_with(char::is_uppercase)
    }

    fn check_capitalized(name: &str) -> Result<(), NameError> {
        if Self::is_capitalized(name) {
            Ok(())
        } else {
            Err(NameError::NotCapitalized(SmolStr::new(name)))
        }
    }

    fn check_uncapitalized_non_keyword(name: &str) -> Result<(), NameError> {
        if Self::is_capitalized(name) {
            Err(NameError::Capitalized(SmolStr::new(name)))
        } else if KEYWORDS.contains(&name) {
            Err(NameError::Reserved(SmolStr::new(name)))
        } else {
            Ok(())
        }
    }
}

/// Defines a distinct name type, so that names of different kinds of things cannot be mixed up.
/// Every value of the type satisfies the given `NameRule`.
#[macro_export]
macro_rules! define_name {
    ($name:ident, $rule:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub struct $name($crate::SmolStr);

        impl $name {
            /// # Errors
            ///
            /// If `name` breaks the rule for this kind of name.
            pub fn new(name: impl Into<$crate::SmolStr>) -> Result<Self, $crate::NameError> {
                let text: $crate::SmolStr = name.into();
                $crate::NameRule::$rule.normalized(&text).map(Self)
            }
        }

        #[cfg(test)]
        impl $name {
            #[must_use]
            pub fn as_str(&self) -> &str {
                self.0.as_str()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(formatter, "{}", self.0)
            }
        }
    };
}

// The name of a type of any kind. Every type name is unique in a `TypeRegistry`, whatever kind of type it names.
define_name!(TypeName, Type);
define_name!(StructName, Capitalized);
define_name!(EnumName, Capitalized);
define_name!(NewTypeName, Capitalized);
define_name!(VariantName, Capitalized);
define_name!(FieldName, Uncapitalized);

macro_rules! convert_to_type_name {
    ($($kind_name:ident),+) => {
        $(
            impl From<&$kind_name> for TypeName {
                fn from(kind_name: &$kind_name) -> Self {
                    Self(kind_name.0.clone())
                }
            }
        )+
    };
}

convert_to_type_name!(StructName, EnumName, NewTypeName);

#[cfg(test)]
mod tests {
    use super::*;

    define_name!(ExampleName, Type);

    #[test]
    fn test_defined_name_construction_and_display() {
        let name: ExampleName = ExampleName::new("Point2D").unwrap();
        assert_eq!(name, ExampleName::new(SmolStr::new("Point2D")).unwrap());
        assert_ne!(name, ExampleName::new("Point3D").unwrap());
        assert_eq!(name.as_str(), "Point2D");
        assert_eq!(format!("{name}"), "Point2D");
        assert_eq!(ExampleName::new(""), Err(NameError::Empty));
    }

    #[test]
    fn test_kind_names_convert_to_type_names() {
        let point: TypeName = TypeName::new("Point").unwrap();
        assert_eq!(TypeName::from(&StructName::new("Point").unwrap()), point);
        assert_eq!(TypeName::from(&EnumName::new("Point").unwrap()), point);
        assert_eq!(TypeName::from(&NewTypeName::new("Point").unwrap()), point);
    }

    const ALL_RULES: [NameRule; 3] = [NameRule::Type, NameRule::Capitalized, NameRule::Uncapitalized];

    #[test]
    fn test_every_rule_rejects_text_that_is_not_a_name() {
        for rule in ALL_RULES {
            assert_eq!(rule.check(""), Err(NameError::Empty));
            for number in ["1", "2x", "+1", "-1"] {
                assert_eq!(rule.check(number), Err(NameError::Number(SmolStr::new(number))));
            }
            for (name, character) in [
                ("a b", ' '),
                ("a.b", '.'),
                ("a(", '('),
                ("a\"", '"'),
                ("a#", '#'),
                ("a::b", ':'),
                ("a'", '\''),
                ("x²", '²'),
                ("\u{301}a", '\u{301}'),
            ] {
                let expected: NameError = NameError::InvalidCharacter {
                    name: SmolStr::new(name),
                    character,
                };
                assert_eq!(rule.check(name), Err(expected));
            }
        }
    }

    #[test]
    fn test_names_are_normalized() {
        assert_eq!(FieldName::new("caf\u{65}\u{301}"), FieldName::new("caf\u{E9}"));
        assert_eq!(
            NameRule::Uncapitalized.normalized("q\u{301}"),
            Ok(SmolStr::new("q\u{301}"))
        );
    }

    #[test]
    fn test_joiners_and_non_ascii_digits_may_be_in_names() {
        // Zero-width non-joiner, zero-width joiner, and Arabic-Indic digit three.
        for name in ["a\u{200C}b", "a\u{200D}b", "\u{663}x"] {
            assert_eq!(NameRule::Uncapitalized.check(name), Ok(()));
        }
    }

    #[test]
    fn test_capitalized_names() {
        for rule in [NameRule::Type, NameRule::Capitalized] {
            for name in ["P", "Point2D", "Ünit", "A_-+*/%<>=!?", "List", "Option"] {
                assert_eq!(rule.check(name), Ok(()));
            }
            for name in ["point", "_Point", "+", "="] {
                assert_eq!(rule.check(name), Err(NameError::NotCapitalized(SmolStr::new(name))));
            }
        }
    }

    #[test]
    fn test_uncapitalized_names() {
        for name in [
            "x",
            "_",
            "=",
            "+",
            "sqrt",
            "size",
            "enemy_distance",
            "ai-control-step",
            "empty?",
            "-x",
        ] {
            assert_eq!(NameRule::Uncapitalized.check(name), Ok(()));
        }
        assert_eq!(
            NameRule::Uncapitalized.check("Point"),
            Err(NameError::Capitalized(SmolStr::new("Point")))
        );
        for keyword in KEYWORDS {
            assert_eq!(
                NameRule::Uncapitalized.check(keyword),
                Err(NameError::Reserved(SmolStr::new(keyword)))
            );
        }
    }

    #[test]
    fn test_only_any_type_can_be_the_unit_type() {
        assert_eq!(NameRule::Type.check("()"), Ok(()));
        for rule in ALL_RULES.into_iter().filter(|&rule| rule != NameRule::Type) {
            let expected: NameError = NameError::InvalidCharacter {
                name: SmolStr::new("()"),
                character: '(',
            };
            assert_eq!(rule.check("()"), Err(expected));
        }
    }
}

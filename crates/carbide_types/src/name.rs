use crate::error::NameError;
use crate::keyword::Keyword;
use crate::unprintable::Unprintable;
use crate::word::SourceWord;
use smol_str::SmolStr;
use std::iter::once;
use unicode_ident::is_xid_continue;
use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// The characters that a name may consist of, besides those that may continue a Unicode identifier.
const NAME_SYMBOLS: &str = "_-+*/%<>=!?";

/// What the text of a name must satisfy, depending on what it names. Whether a name is already taken, by a
/// built-in definition or by another one of the program, is not a property of its text and is not checked here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameRule {
    /// A type or an enum variant: capitalized.
    Capitalized,
    /// A struct field, variable, or function: not capitalized, and not a keyword.
    Uncapitalized,
    /// Any word that is read as a name, whatever it names.
    Word,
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
        Self::check_word(name)?;
        match self {
            Self::Capitalized => Self::check_capitalized(name),
            Self::Uncapitalized => Self::check_uncapitalized_non_keyword(name),
            Self::Word => Ok(()),
        }
    }

    /// Checks that the source text `name` would be read as a name, and not as something else or as several words.
    /// Only an ASCII digit, optionally after a sign, makes a word a number. `true`, `false`, and the floats that have no
    /// digits, such as `Float64_NAN` or `-Float32_INFINITY`, are literals too.
    fn check_word(name: &str) -> Result<(), NameError> {
        if name.is_empty() {
            return Err(NameError::Empty);
        }
        if SourceWord::is_number(name) {
            return Err(NameError::Number(SmolStr::new(name)));
        }
        if SourceWord::named_literal(name).is_some() {
            return Err(NameError::Literal(SmolStr::new(name)));
        }
        // A combining mark at the start would attach to whatever precedes the name.
        let leading_mark: Option<char> = name.chars().next().filter(|&first| is_combining_mark(first));
        let invalid: Option<char> = leading_mark.or_else(|| {
            // Some characters that may continue an identifier are invisible, such as the Hangul fillers.
            name.chars().find(|&character| {
                !(is_xid_continue(character) || NAME_SYMBOLS.contains(character))
                    || Unprintable::new(character).is_some()
            })
        });
        match invalid {
            Some(character) => Err(NameError::InvalidCharacter {
                name: SmolStr::new(name),
                character,
            }),
            None => Ok(()),
        }
    }

    /// Whether `name` starts with an uppercase or titlecase letter, as the names of types and constructors do.
    #[must_use]
    pub fn is_capitalized(name: &str) -> bool {
        // A titlecase letter, such as `ǅ`, is not uppercase, but it does have a separate lowercase form.
        name.chars()
            .next()
            .is_some_and(|first: char| first.is_uppercase() || first.to_lowercase().ne(once(first)))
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
        } else if Keyword::from_text(name).is_some() {
            Err(NameError::Reserved(SmolStr::new(name)))
        } else {
            Ok(())
        }
    }
}

/// Defines a distinct name type, so that names of different kinds of things cannot be mixed up.
/// Every value of the type satisfies the given `NameRule`.
///
/// The crate that uses this macro needs `smol_str` as a direct dependency and a `test-support` feature.
#[macro_export]
macro_rules! define_name {
    ($name:ident, $rule:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        pub struct $name(smol_str::SmolStr);

        impl $name {
            /// # Errors
            ///
            /// If `name` breaks the rule for this kind of name.
            pub fn new(name: impl Into<smol_str::SmolStr>) -> Result<Self, $crate::NameError> {
                let text: smol_str::SmolStr = name.into();
                $crate::NameRule::$rule.normalized(&text).map(Self)
            }
        }

        impl TryFrom<smol_str::SmolStr> for $name {
            type Error = $crate::NameError;

            fn try_from(name: smol_str::SmolStr) -> Result<Self, Self::Error> {
                Self::new(name)
            }
        }

        impl PartialEq<str> for $name {
            fn eq(&self, other: &str) -> bool {
                self.0 == other
            }
        }

        // For tests, including those of other crates, where `cfg(test)` is off for a dependency. The `test-support`
        // feature here is that of the crate that expands this macro, so that crate has to declare it, and to enable
        // the same feature of its own dependencies if their tests need those accessors too.
        #[cfg(any(test, feature = "test-support"))]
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
define_name!(TypeName, Capitalized);
define_name!(StructName, Capitalized);
define_name!(EnumName, Capitalized);
define_name!(NewTypeName, Capitalized);
define_name!(VariantName, Capitalized);
define_name!(FieldName, Uncapitalized);
define_name!(FunctionName, Uncapitalized);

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

    define_name!(ExampleName, Capitalized);

    #[test]
    fn test_defined_name_construction_and_display() {
        let name: ExampleName = ExampleName::new("Point2D").unwrap();
        assert_eq!(name, ExampleName::new(SmolStr::new("Point2D")).unwrap());
        assert_ne!(name, ExampleName::new("Point3D").unwrap());
        assert_eq!(name.as_str(), "Point2D");
        assert_eq!(format!("{name}"), "Point2D");
        assert!(name == *"Point2D");
        assert!(name != *"Point3D");
        assert_eq!(ExampleName::new(""), Err(NameError::Empty));
    }

    #[test]
    fn test_kind_names_convert_to_type_names() {
        let point: TypeName = TypeName::new("Point").unwrap();
        assert_eq!(TypeName::from(&StructName::new("Point").unwrap()), point);
        assert_eq!(TypeName::from(&EnumName::new("Point").unwrap()), point);
        assert_eq!(TypeName::from(&NewTypeName::new("Point").unwrap()), point);
    }

    const ALL_RULES: [NameRule; 3] = [NameRule::Capitalized, NameRule::Uncapitalized, NameRule::Word];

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
    fn test_no_rule_accepts_unprintable_characters_anywhere() {
        // A combining grapheme joiner, Hangul fillers, and a Khmer inherent vowel, all of which may continue a
        // Unicode identifier.
        for character in ['\u{34F}', '\u{115F}', '\u{1160}', '\u{17B4}', '\u{3164}', '\u{FFA0}'] {
            for name in [format!("A{character}"), format!("A{character}b")] {
                let expected: NameError = NameError::InvalidCharacter {
                    name: SmolStr::new(&name),
                    character,
                };
                for rule in ALL_RULES {
                    assert_eq!(rule.check(&name), Err(expected.clone()), "{name:?}");
                }
            }
        }
        let filler_first: NameError = NameError::InvalidCharacter {
            name: SmolStr::new("\u{3164}a"),
            character: '\u{3164}',
        };
        assert_eq!(NameRule::Word.check("\u{3164}a"), Err(filler_first));
    }

    #[test]
    fn test_variation_selectors_may_be_in_names() {
        assert_eq!(NameRule::Uncapitalized.check("a\u{FE0F}"), Ok(()));
    }

    #[test]
    fn test_word_rule_accepts_any_name() {
        for name in ["x", "Point", "let", "+"] {
            assert_eq!(NameRule::Word.check(name), Ok(()));
        }
    }

    #[test]
    fn test_no_rule_accepts_literals() {
        for rule in ALL_RULES {
            for literal in ["true", "false", "Float64_NAN", "-Float32_INFINITY"] {
                let expected: NameError = NameError::Literal(SmolStr::new(literal));
                assert_eq!(rule.check(literal), Err(expected));
            }
        }
    }

    #[test]
    fn test_capitalized_names() {
        for name in [
            "P",
            "Point2D",
            "Ünit",
            "A_-+*/%<>=!?",
            "List",
            "Option",
            "Void",
            "ǅ",
            "ᾼ",
        ] {
            assert_eq!(NameRule::Capitalized.check(name), Ok(()));
        }
        for name in ["point", "_Point", "+", "=", "ǆ", "中", "ع"] {
            let expected: NameError = NameError::NotCapitalized(SmolStr::new(name));
            assert_eq!(NameRule::Capitalized.check(name), Err(expected));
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
        for keyword in Keyword::ALL.map(Keyword::as_str) {
            assert_eq!(
                NameRule::Uncapitalized.check(keyword),
                Err(NameError::Reserved(SmolStr::new(keyword)))
            );
        }
    }

    #[test]
    fn test_no_rule_accepts_parentheses() {
        for rule in ALL_RULES {
            let expected: NameError = NameError::InvalidCharacter {
                name: SmolStr::new("()"),
                character: '(',
            };
            assert_eq!(rule.check("()"), Err(expected));
        }
    }
}

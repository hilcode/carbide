/// How a word of source text is read, whatever it then names.
pub struct SourceWord;

impl SourceWord {
    /// The value of `word`, if it is read as a `Bool` literal.
    #[must_use]
    pub fn bool_literal(word: &str) -> Option<bool> {
        word.parse().ok()
    }

    /// Whether `word` is read as a number: it starts with an ASCII digit, optionally after a sign.
    #[must_use]
    pub fn is_number(word: &str) -> bool {
        Self::split_sign(word)
            .1
            .starts_with(|first: char| first.is_ascii_digit())
    }

    /// Splits the optional sign of a number from what follows it. The sign is empty if there is none.
    #[must_use]
    pub fn split_sign(word: &str) -> (&str, &str) {
        word.split_at(usize::from(word.starts_with(['+', '-'])))
    }
}

#[cfg(test)]
mod tests {
    use super::SourceWord;

    #[test]
    fn test_what_is_a_bool_literal() {
        assert_eq!(SourceWord::bool_literal("true"), Some(true));
        assert_eq!(SourceWord::bool_literal("false"), Some(false));
        for word in ["", "True", "truex", "1"] {
            assert_eq!(SourceWord::bool_literal(word), None, "{word}");
        }
    }

    #[test]
    fn test_what_is_a_number() {
        for word in ["1", "-1", "+1", "1abc"] {
            assert!(SourceWord::is_number(word), "{word}");
        }
        for word in ["", "-", "+", ".", ".5", "-.5", "x1", "-x", "--1"] {
            assert!(!SourceWord::is_number(word), "{word}");
        }
    }

    #[test]
    fn test_split_sign() {
        for (word, expected) in [
            ("", ("", "")),
            ("1", ("", "1")),
            ("+1", ("+", "1")),
            ("-x", ("-", "x")),
            ("--1", ("-", "-1")),
        ] {
            assert_eq!(SourceWord::split_sign(word), expected, "{word}");
        }
    }
}

use crate::literal::LiteralValue;

/// How a word of source text is read, whatever it then names.
pub struct SourceWord;

impl SourceWord {
    /// The value of `word`, if it is read as a `Bool` literal.
    fn bool_literal(word: &str) -> Option<bool> {
        word.parse().ok()
    }

    /// The floats that have no digits, each with the word that stands for it. A word can also be written with a `+`,
    /// and that of a `NaN` with a `-`; neither changes the value.
    const NON_FINITE_WORDS: [(&'static str, LiteralValue); 6] = [
        ("Float32_INFINITY", LiteralValue::F32(f32::INFINITY)),
        ("-Float32_INFINITY", LiteralValue::F32(f32::NEG_INFINITY)),
        ("Float32_NAN", LiteralValue::F32(f32::NAN)),
        ("Float64_INFINITY", LiteralValue::F64(f64::INFINITY)),
        ("-Float64_INFINITY", LiteralValue::F64(f64::NEG_INFINITY)),
        ("Float64_NAN", LiteralValue::F64(f64::NAN)),
    ];

    /// The value of `word`, if it is read as a literal although it looks like a name: a `Bool`, or a float that has no
    /// digits, such as `Float64_NAN` or `-Float32_INFINITY`.
    #[must_use]
    pub fn named_literal(word: &str) -> Option<LiteralValue> {
        if let Some(value) = Self::bool_literal(word) {
            return Some(LiteralValue::Bool(value));
        }
        if let Some(literal) = Self::non_finite_literal(word) {
            return Some(literal);
        }
        let (sign, unsigned): (&str, &str) = Self::split_sign(word);
        // Only one sign may be written, so what follows it must not have a sign of its own.
        if sign.is_empty() || unsigned.starts_with('-') {
            return None;
        }
        Self::non_finite_literal(unsigned).filter(|literal: &LiteralValue| sign == "+" || Self::is_nan(literal))
    }

    /// The word that stands for `literal`, if it is a float that has no digits.
    #[must_use]
    pub fn non_finite_word(literal: &LiteralValue) -> Option<&'static str> {
        Self::NON_FINITE_WORDS
            .iter()
            .find(|(_, candidate): &&(&str, LiteralValue)| {
                // A `NaN` is not equal to itself.
                candidate == literal
                    || (Self::is_nan(literal)
                        && Self::is_nan(candidate)
                        && candidate.primitive_type() == literal.primitive_type())
            })
            .map(|&(word, _): &(&'static str, LiteralValue)| word)
    }

    /// The float that `word` stands for, if it is one of the words for the floats that have no digits.
    fn non_finite_literal(word: &str) -> Option<LiteralValue> {
        Self::NON_FINITE_WORDS
            .iter()
            .find(|(candidate, _): &&(&str, LiteralValue)| *candidate == word)
            .map(|(_, literal): &(&str, LiteralValue)| literal.clone())
    }

    const fn is_nan(literal: &LiteralValue) -> bool {
        match literal {
            LiteralValue::F32(number) => number.is_nan(),
            LiteralValue::F64(number) => number.is_nan(),
            _ => false,
        }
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
    use crate::literal::LiteralValue;

    #[test]
    fn test_what_is_a_bool_literal() {
        assert_eq!(SourceWord::bool_literal("true"), Some(true));
        assert_eq!(SourceWord::bool_literal("false"), Some(false));
        for word in ["", "True", "truex", "1"] {
            assert_eq!(SourceWord::bool_literal(word), None, "{word}");
        }
    }

    #[test]
    fn test_literals_that_look_like_names() {
        for (word, expected) in [
            ("true", LiteralValue::Bool(true)),
            ("Float32_INFINITY", LiteralValue::F32(f32::INFINITY)),
            ("+Float32_INFINITY", LiteralValue::F32(f32::INFINITY)),
            ("-Float32_INFINITY", LiteralValue::F32(f32::NEG_INFINITY)),
            ("Float64_INFINITY", LiteralValue::F64(f64::INFINITY)),
            ("+Float64_INFINITY", LiteralValue::F64(f64::INFINITY)),
            ("-Float64_INFINITY", LiteralValue::F64(f64::NEG_INFINITY)),
        ] {
            assert_eq!(SourceWord::named_literal(word), Some(expected), "{word}");
        }
        for word in ["Float32_NAN", "-Float32_NAN"] {
            let literal: Option<LiteralValue> = SourceWord::named_literal(word);
            assert!(
                matches!(literal, Some(LiteralValue::F32(number)) if number.is_nan()),
                "{word}"
            );
        }
        for word in ["Float64_NAN", "+Float64_NAN"] {
            let literal: Option<LiteralValue> = SourceWord::named_literal(word);
            assert!(
                matches!(literal, Some(LiteralValue::F64(number)) if number.is_nan()),
                "{word}"
            );
        }
        for word in [
            "",
            "-",
            "-true",
            "Float64",
            "Float64_INF",
            "float64_infinity",
            "--Float64_NAN",
            "+-Float32_INFINITY",
            "-+Float32_NAN",
            "-Float32_INF",
        ] {
            assert_eq!(SourceWord::named_literal(word), None, "{word}");
        }
    }

    #[test]
    fn test_floats_without_digits_have_words() {
        for (literal, word) in [
            (LiteralValue::F32(f32::INFINITY), "Float32_INFINITY"),
            (LiteralValue::F32(f32::NEG_INFINITY), "-Float32_INFINITY"),
            (LiteralValue::F32(f32::NAN), "Float32_NAN"),
            (LiteralValue::F64(f64::INFINITY), "Float64_INFINITY"),
            (LiteralValue::F64(f64::NEG_INFINITY), "-Float64_INFINITY"),
            (LiteralValue::F64(f64::NAN), "Float64_NAN"),
        ] {
            assert_eq!(SourceWord::non_finite_word(&literal), Some(word));
            let read_back: LiteralValue = SourceWord::named_literal(word).unwrap();
            assert_eq!(SourceWord::non_finite_word(&read_back), Some(word));
        }
        for literal in [
            LiteralValue::F32(1.0),
            LiteralValue::F64(-1.0),
            LiteralValue::Bool(true),
        ] {
            assert_eq!(SourceWord::non_finite_word(&literal), None, "{literal:?}");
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

//! Interpretation of the text of numeric literals and escape sequences.

use crate::error::ParseErrorKind;
use carbide_types::{LiteralValue, PrimitiveType, SourceWord};
use smol_str::SmolStr;
use std::num::ParseIntError;
use std::str::Chars;
use std::str::FromStr;

const DECIMAL: u32 = 10;

/// The shape of the part of a numeric literal that precedes its type suffix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NumberShape {
    Integer,
    Fractional,
}

#[derive(Debug, PartialEq, Eq)]
struct SplitNumber<'word> {
    radix: u32,
    shape: NumberShape,
    /// The sign and digits, without radix prefix or `_` separators, as Rust's parsers expect.
    value_text: String,
    suffix: &'word str,
}

impl<'word> SplitNumber<'word> {
    /// Removes a `0b`, `0o`, or `0x` prefix, returning the base of the digits that follow.
    fn split_radix(unsigned: &str) -> (u32, &str) {
        [("0b", 2), ("0o", 8), ("0x", 16)]
            .into_iter()
            .find_map(|(prefix, radix): (&str, u32)| unsigned.strip_prefix(prefix).map(|digits: &str| (radix, digits)))
            .unwrap_or((DECIMAL, unsigned))
    }

    /// Removes a digit and any further digits and `_` separators, or returns `None` if the text
    /// does not start with a digit.
    fn skip_digits(text: &str, radix: u32) -> Option<&str> {
        text.starts_with(|character: char| character.is_digit(radix))
            .then(|| text.trim_start_matches(|character: char| character == '_' || character.is_digit(radix)))
    }

    /// Splits `[+-]digits(.digits)?([eE][+-]?digits)?suffix`, or `[+-]0x digits suffix` and its
    /// binary and octal equivalents. Digits after the first may be separated by `_`.
    fn split(word: &'word str) -> Option<Self> {
        let (sign, unsigned): (&str, &str) = SourceWord::split_sign(word);
        let (radix, body): (u32, &str) = Self::split_radix(unsigned);
        let mut suffix: &str = Self::skip_digits(body, radix)?;
        let mut shape: NumberShape = NumberShape::Integer;
        if radix == DECIMAL {
            if let Some(fraction) = suffix.strip_prefix('.') {
                suffix = Self::skip_digits(fraction, radix)?;
                shape = NumberShape::Fractional;
            }
            if let Some(exponent) = suffix.strip_prefix(['e', 'E']) {
                suffix = Self::skip_digits(SourceWord::split_sign(exponent).1, radix)?;
                shape = NumberShape::Fractional;
            }
        }
        let digits: &str = &body[..body.len() - suffix.len()];
        Some(Self {
            radix,
            shape,
            value_text: format!("{sign}{}", digits.replace('_', "")),
            suffix,
        })
    }

    /// The text is already known to be well-formed, so the only possible failure is its range.
    fn integer<Integer>(&self, parse: fn(&str, u32) -> Result<Integer, ParseIntError>) -> Option<Integer> {
        parse(&self.value_text, self.radix).ok()
    }

    /// Whether every digit before the exponent is zero, so that the number written is zero.
    fn is_written_as_zero(&self) -> bool {
        self.value_text
            .chars()
            .take_while(|&character: &char| !matches!(character, 'e' | 'E'))
            .all(|character: char| !matches!(character, '1'..='9'))
    }

    /// Rust parses oversized floats as infinity and tiny ones as zero, neither of which a literal must silently
    /// become.
    fn float<Float: FromStr + Into<f64> + Copy>(&self) -> Option<Float> {
        self.value_text.parse().ok().filter(|&value: &Float| {
            let widened: f64 = value.into();
            widened.is_finite() && (widened != 0.0 || self.is_written_as_zero())
        })
    }
}

/// Parses the text of a numeric literal, such as `-0x1Fu8` or `1.5e3f64`.
pub(crate) struct NumberLiteral;

impl NumberLiteral {
    /// Whether `word` is a number without a digit before its decimal point, such as `-.5f64`.
    pub(crate) fn lacks_integer_digits(word: &str) -> bool {
        let (_, unsigned): (&str, &str) = SourceWord::split_sign(word);
        unsigned
            .strip_prefix('.')
            .is_some_and(|fraction: &str| fraction.starts_with(|first: char| first.is_ascii_digit()))
    }

    pub(crate) fn parse(word: &str) -> Result<LiteralValue, ParseErrorKind> {
        let parts: SplitNumber<'_> = SplitNumber::split(word).ok_or_else(|| ParseErrorKind::malformed_number(word))?;
        if parts.suffix.is_empty() {
            return Err(ParseErrorKind::MissingNumberSuffix(SmolStr::new(word)));
        }
        let literal: Option<LiteralValue> = match PrimitiveType::from_literal_suffix(parts.suffix) {
            Some(PrimitiveType::F32) if parts.radix == DECIMAL => parts.float::<f32>().map(LiteralValue::F32),
            Some(PrimitiveType::F64) if parts.radix == DECIMAL => parts.float::<f64>().map(LiteralValue::F64),
            _ if parts.shape == NumberShape::Fractional => return Err(ParseErrorKind::malformed_number(word)),
            Some(PrimitiveType::I8) => parts.integer(i8::from_str_radix).map(LiteralValue::I8),
            Some(PrimitiveType::I16) => parts.integer(i16::from_str_radix).map(LiteralValue::I16),
            Some(PrimitiveType::I32) => parts.integer(i32::from_str_radix).map(LiteralValue::I32),
            Some(PrimitiveType::I64) => parts.integer(i64::from_str_radix).map(LiteralValue::I64),
            Some(PrimitiveType::I128) => parts.integer(i128::from_str_radix).map(LiteralValue::I128),
            Some(PrimitiveType::U8) => parts.integer(u8::from_str_radix).map(LiteralValue::U8),
            Some(PrimitiveType::U16) => parts.integer(u16::from_str_radix).map(LiteralValue::U16),
            Some(PrimitiveType::U32) => parts.integer(u32::from_str_radix).map(LiteralValue::U32),
            Some(PrimitiveType::U64) => parts.integer(u64::from_str_radix).map(LiteralValue::U64),
            Some(PrimitiveType::U128) => parts.integer(u128::from_str_radix).map(LiteralValue::U128),
            Some(
                PrimitiveType::Void
                | PrimitiveType::Bool
                | PrimitiveType::F32
                | PrimitiveType::F64
                | PrimitiveType::Char
                | PrimitiveType::String,
            )
            | None => return Err(ParseErrorKind::malformed_number(word)),
        };
        literal.ok_or_else(|| ParseErrorKind::number_out_of_range(word))
    }
}

/// The escape sequences allowed in character and string literals.
pub(crate) struct EscapeSequence;

impl EscapeSequence {
    /// Decodes the escape sequence that follows a backslash, consuming it from `characters`.
    pub(crate) fn decode(characters: &mut Chars<'_>) -> Result<char, ParseErrorKind> {
        let remaining: &str = characters.as_str();
        let decoded: Option<char> = match characters.next() {
            Some('n') => Some('\n'),
            Some('r') => Some('\r'),
            Some('t') => Some('\t'),
            Some('0') => Some('\0'),
            Some(quoted @ ('\\' | '\'' | '"')) => Some(quoted),
            Some('u') => Self::decode_unicode(characters),
            _ => None,
        };
        decoded.ok_or_else(|| {
            let consumed: &str = &remaining[..remaining.len() - characters.as_str().len()];
            ParseErrorKind::InvalidEscape(SmolStr::new(format!("\\{consumed}")))
        })
    }

    /// Decodes the `{1F600}` part of a `\u{1F600}` escape.
    fn decode_unicode(characters: &mut Chars<'_>) -> Option<char> {
        let body: &str = characters.as_str().strip_prefix('{')?;
        let (digits, rest): (&str, &str) = body.split_once('}')?;
        if digits.is_empty() || digits.len() > 6 || !digits.chars().all(|digit: char| digit.is_ascii_hexdigit()) {
            return None;
        }
        let decoded: char = u32::from_str_radix(digits, 16).ok().and_then(char::from_u32)?;
        *characters = rest.chars();
        Some(decoded)
    }
}

#[cfg(test)]
mod tests {
    use super::EscapeSequence;
    use super::NumberLiteral;
    use crate::error::ParseErrorKind;
    use carbide_types::LiteralValue;
    use smol_str::SmolStr;
    use std::str::Chars;

    #[test]
    fn test_every_numeric_type() {
        let cases: [(&str, LiteralValue); 15] = [
            ("-128i8", LiteralValue::I8(i8::MIN)),
            ("-16i16", LiteralValue::I16(-16)),
            ("42i32", LiteralValue::I32(42)),
            ("-10i64", LiteralValue::I64(-10)),
            (
                "170141183460469231731687303715884105727i128",
                LiteralValue::I128(i128::MAX),
            ),
            ("255u8", LiteralValue::U8(255)),
            ("16u16", LiteralValue::U16(16)),
            ("32u32", LiteralValue::U32(32)),
            ("64u64", LiteralValue::U64(64)),
            (
                "340282366920938463463374607431768211455u128",
                LiteralValue::U128(u128::MAX),
            ),
            ("1.5f32", LiteralValue::F32(1.5)),
            ("3.25f64", LiteralValue::F64(3.25)),
            ("-2f64", LiteralValue::F64(-2.0)),
            ("1e3f64", LiteralValue::F64(1000.0)),
            ("25E-1f32", LiteralValue::F32(2.5)),
        ];
        for (word, expected) in cases {
            assert_eq!(NumberLiteral::parse(word), Ok(expected), "{word}");
        }
    }

    #[test]
    fn test_leading_plus() {
        assert_eq!(NumberLiteral::parse("+5i32"), Ok(LiteralValue::I32(5)));
        assert_eq!(NumberLiteral::parse("+5u8"), Ok(LiteralValue::U8(5)));
        assert_eq!(NumberLiteral::parse("+1.5f64"), Ok(LiteralValue::F64(1.5)));
    }

    #[test]
    fn test_binary_octal_and_hexadecimal() {
        let cases: [(&str, LiteralValue); 7] = [
            ("0b101u8", LiteralValue::U8(5)),
            ("0o17i32", LiteralValue::I32(15)),
            ("0xffu8", LiteralValue::U8(255)),
            ("0xAbCi64", LiteralValue::I64(0xABC)),
            ("-0x80i8", LiteralValue::I8(i8::MIN)),
            ("+0b1i16", LiteralValue::I16(1)),
            ("0x1f32u32", LiteralValue::U32(0x1F32)),
        ];
        for (word, expected) in cases {
            assert_eq!(NumberLiteral::parse(word), Ok(expected), "{word}");
        }
    }

    #[test]
    fn test_digit_separators() {
        let cases: [(&str, LiteralValue); 5] = [
            ("1_000_000i32", LiteralValue::I32(1_000_000)),
            ("255_u8", LiteralValue::U8(255)),
            ("1__0_u8", LiteralValue::U8(10)),
            ("0b1111_0000u8", LiteralValue::U8(0xF0)),
            ("1_0.2_5e0_1f64", LiteralValue::F64(102.5)),
        ];
        for (word, expected) in cases {
            assert_eq!(NumberLiteral::parse(word), Ok(expected), "{word}");
        }
    }

    #[test]
    fn test_missing_suffix() {
        for word in ["42", "-1.5", "1e+3", "0x1f32"] {
            let expected: ParseErrorKind = ParseErrorKind::MissingNumberSuffix(SmolStr::new(word));
            assert_eq!(NumberLiteral::parse(word), Err(expected));
        }
    }

    #[test]
    fn test_malformed_numbers() {
        for word in [
            "1.f64", "1.5i32", "1e3u8", "1ef64", "1i33", "1abc", "1.2.3f64", "1._5f64", "1e_3f64", "0x", "0x_1u8",
            "0b2u8", "0o8u8", "0X1u8", "0b1f64", "0x1.8u8",
        ] {
            let expected: ParseErrorKind = ParseErrorKind::MalformedNumber(SmolStr::new(word));
            assert_eq!(NumberLiteral::parse(word), Err(expected));
        }
    }

    #[test]
    fn test_out_of_range_numbers() {
        for word in [
            "128i8", "256u8", "-1u32", "-0u8", "0xFFi8", "-0x81i8", "1e39f32", "1e309f64",
        ] {
            let expected: ParseErrorKind = ParseErrorKind::NumberOutOfRange(SmolStr::new(word));
            assert_eq!(NumberLiteral::parse(word), Err(expected));
        }
    }

    #[test]
    fn test_floats_that_round_to_zero_are_out_of_range() {
        for word in ["1e-999f64", "-1e-999f64", "0.001e-999f64", "1e-46f32", "2e-324f64"] {
            let expected: ParseErrorKind = ParseErrorKind::NumberOutOfRange(SmolStr::new(word));
            assert_eq!(NumberLiteral::parse(word), Err(expected), "{word}");
        }
    }

    #[test]
    fn test_zeros_and_tiny_nonzero_floats_are_in_range() {
        let cases: [(&str, LiteralValue); 6] = [
            ("0f64", LiteralValue::F64(0.0)),
            ("-0.0f64", LiteralValue::F64(-0.0)),
            ("0.000e5f32", LiteralValue::F32(0.0)),
            ("0e-999f64", LiteralValue::F64(0.0)),
            ("1e-45f32", LiteralValue::F32(f32::from_bits(1))),
            ("4.9e-324f64", LiteralValue::F64(f64::from_bits(1))),
        ];
        for (word, expected) in cases {
            assert_eq!(NumberLiteral::parse(word), Ok(expected), "{word}");
        }
    }

    #[test]
    fn test_valid_escapes() {
        let cases: [(&str, char); 9] = [
            ("n", '\n'),
            ("r", '\r'),
            ("t", '\t'),
            ("0", '\0'),
            ("\\", '\\'),
            ("'", '\''),
            ("\"", '"'),
            ("u{41}", 'A'),
            ("u{1F600}", '😀'),
        ];
        for (text, expected) in cases {
            let mut characters: Chars<'_> = text.chars();
            assert_eq!(EscapeSequence::decode(&mut characters), Ok(expected), "{text}");
            assert_eq!(characters.as_str(), "");
        }
    }

    #[test]
    fn test_invalid_escapes() {
        let cases: [(&str, &str); 8] = [
            ("", "\\"),
            ("q", "\\q"),
            ("u41", "\\u"),
            ("u{41", "\\u"),
            ("u{}", "\\u"),
            ("u{+41}", "\\u"),
            ("u{D800}", "\\u"),
            ("u{0000041}", "\\u"),
        ];
        for (text, reported) in cases {
            let expected: ParseErrorKind = ParseErrorKind::InvalidEscape(SmolStr::new(reported));
            assert_eq!(EscapeSequence::decode(&mut text.chars()), Err(expected), "{text}");
        }
    }
}

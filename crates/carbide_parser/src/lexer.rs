use crate::error::ParseError;
use crate::error::ParseErrorKind;
use crate::literal::EscapeSequence;
use crate::literal::NonFiniteFloat;
use crate::literal::NumberLiteral;
use crate::span::SourcePosition;
use crate::span::Span;
use crate::span::Spanned;
use crate::symbol::Symbol;
use carbide_ast::LiteralValue;
use smol_str::SmolStr;
use std::iter::once;
use std::str::Chars;

/// The fields of a field access, such as `start.x` in `line.start.x`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FieldChain {
    first: Spanned<Symbol>,
    further: Vec<Spanned<Symbol>>,
}

impl FieldChain {
    pub(crate) const fn new(first: Spanned<Symbol>, further: Vec<Spanned<Symbol>>) -> Self {
        Self { first, further }
    }

    pub(crate) fn count(&self) -> usize {
        1 + self.further.len()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Spanned<Symbol>> {
        once(&self.first).chain(&self.further)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Token {
    OpenParenthesis,
    CloseParenthesis,
    Literal(LiteralValue),
    Symbol(Symbol),
    /// A word such as `line.start.x`. The dot is pure syntax: it is neither part of a name nor
    /// an operator.
    FieldAccess {
        instance: Spanned<Symbol>,
        fields: FieldChain,
    },
}

const FIELD_SEPARATOR: char = '.';
const LINE_BREAK: char = '\n';

pub(crate) type SpannedToken = Spanned<Token>;

/// Produces the tokens of a source text one at a time, skipping whitespace and `#` comments.
pub(crate) struct Lexer<'source> {
    remaining: &'source str,
    position: SourcePosition,
}

impl<'source> Lexer<'source> {
    pub(crate) const fn new(source: &'source str) -> Self {
        Self {
            remaining: source,
            position: SourcePosition::START,
        }
    }

    fn peek(&self) -> Option<char> {
        self.remaining.chars().next()
    }

    /// Moves past the first `length` bytes of the remaining text.
    fn advance(&mut self, length: usize) -> &'source str {
        let (consumed, remaining): (&'source str, &'source str) = self.remaining.split_at(length);
        self.position = consumed.chars().fold(self.position, SourcePosition::after);
        self.remaining = remaining;
        consumed
    }

    fn skip_trivia(&mut self) {
        loop {
            let trimmed: &str = self.remaining.trim_start();
            self.advance(self.remaining.len() - trimmed.len());
            if self.peek() != Some('#') {
                return;
            }
            self.advance(self.remaining.find('\n').unwrap_or(self.remaining.len()));
        }
    }

    fn lex_token(&mut self, first: char) -> Result<Token, ParseErrorKind> {
        match first {
            '(' => {
                self.advance(first.len_utf8());
                Ok(Token::OpenParenthesis)
            }
            ')' => {
                self.advance(first.len_utf8());
                Ok(Token::CloseParenthesis)
            }
            '"' => self.lex_string(),
            '\'' => self.lex_character(),
            _ => self.lex_word(),
        }
    }

    /// Lexes a quoted literal and returns its decoded contents, without the quotes. The literal
    /// must end on the line where it starts and be followed by whitespace, a parenthesis, or the
    /// end of the text, as a word is. Whatever was examined is consumed even when the literal is
    /// malformed, so that an error's span covers it.
    fn lex_quoted(&mut self, quote: char, unterminated: ParseErrorKind) -> Result<String, ParseErrorKind> {
        let after_quote: &'source str = &self.remaining[quote.len_utf8()..];
        let mut characters: Chars<'source> = after_quote.chars();
        let contents: Result<String, ParseErrorKind> = Self::decode_quoted(&mut characters, quote, unterminated);
        self.advance(quote.len_utf8() + after_quote.len() - characters.as_str().len());
        let contents: String = contents?;
        if self.peek().is_none_or(Self::ends_word) {
            Ok(contents)
        } else {
            Err(ParseErrorKind::UnseparatedLiteral)
        }
    }

    /// Decodes up to the closing quote, stopping without consuming it at the end of the line.
    fn decode_quoted(
        characters: &mut Chars<'_>,
        quote: char,
        unterminated: ParseErrorKind,
    ) -> Result<String, ParseErrorKind> {
        let mut contents: String = String::new();
        loop {
            if characters.as_str().starts_with(LINE_BREAK) {
                return Err(unterminated);
            }
            match characters.next() {
                None => return Err(unterminated),
                Some('\\') if characters.as_str().starts_with(LINE_BREAK) => {
                    return Err(ParseErrorKind::InvalidEscape(SmolStr::new("\\")));
                }
                Some('\\') => contents.push(EscapeSequence::decode(characters)?),
                Some(character) if character == quote => return Ok(contents),
                Some(character) => contents.push(character),
            }
        }
    }

    fn lex_string(&mut self) -> Result<Token, ParseErrorKind> {
        let contents: String = self.lex_quoted('"', ParseErrorKind::UnterminatedString)?;
        Ok(Token::Literal(LiteralValue::String(SmolStr::new(contents))))
    }

    fn lex_character(&mut self) -> Result<Token, ParseErrorKind> {
        let contents: String = self.lex_quoted('\'', ParseErrorKind::UnterminatedCharacter)?;
        let mut characters: Chars<'_> = contents.chars();
        match (characters.next(), characters.next()) {
            (Some(character), None) => Ok(Token::Literal(LiteralValue::Char(character))),
            _ => Err(ParseErrorKind::CharacterLiteralLength),
        }
    }

    fn lex_word(&mut self) -> Result<Token, ParseErrorKind> {
        let length: usize = self.remaining.find(Self::ends_word).unwrap_or(self.remaining.len());
        let start: SourcePosition = self.position;
        let word: &str = self.advance(length);
        match word.split_once(FIELD_SEPARATOR) {
            Some((instance, fields)) if !NumberLiteral::looks_like(word) => {
                Self::split_field_access(start, instance, fields)
                    .ok_or_else(|| ParseErrorKind::InvalidName(SmolStr::new(word)))
            }
            _ => Self::classify_word(word),
        }
    }

    /// Splits a field access found at `start`, or returns `None` if any of its parts is not a name.
    fn split_field_access(start: SourcePosition, instance: &str, fields: &str) -> Option<Token> {
        let instance: Spanned<Symbol> = Self::locate_symbol(start, instance)?;
        let mut previous_end: SourcePosition = instance.span().end();
        let mut locate_field = |field: &str| {
            let located: Spanned<Symbol> = Self::locate_symbol(previous_end.after(FIELD_SEPARATOR), field)?;
            previous_end = located.span().end();
            Some(located)
        };
        let (first, further): (&str, Option<&str>) = match fields.split_once(FIELD_SEPARATOR) {
            Some((first, further)) => (first, Some(further)),
            None => (fields, None),
        };
        let first: Spanned<Symbol> = locate_field(first)?;
        let further: Vec<Spanned<Symbol>> = match further {
            Some(further) => further
                .split(FIELD_SEPARATOR)
                .map(&mut locate_field)
                .collect::<Option<_>>()?,
            None => Vec::new(),
        };
        Some(Token::FieldAccess {
            instance,
            fields: FieldChain::new(first, further),
        })
    }

    fn locate_symbol(start: SourcePosition, text: &str) -> Option<Spanned<Symbol>> {
        let Ok(Token::Symbol(symbol)) = Self::classify_word(text) else {
            return None;
        };
        let end: SourcePosition = text.chars().fold(start, SourcePosition::after);
        Some(Spanned::new(symbol, Span::new(start, end)))
    }

    fn ends_word(character: char) -> bool {
        character.is_whitespace() || matches!(character, '(' | ')')
    }

    fn classify_word(word: &str) -> Result<Token, ParseErrorKind> {
        if let Some(literal) = NonFiniteFloat::parse(word) {
            return Ok(Token::Literal(literal));
        }
        match word {
            "true" => Ok(Token::Literal(LiteralValue::Bool(true))),
            "false" => Ok(Token::Literal(LiteralValue::Bool(false))),
            _ if NumberLiteral::looks_like(word) => NumberLiteral::parse(word).map(Token::Literal),
            _ => Symbol::new(word).map(Token::Symbol),
        }
    }
}

impl Iterator for Lexer<'_> {
    type Item = Result<SpannedToken, ParseError>;

    fn next(&mut self) -> Option<Self::Item> {
        self.skip_trivia();
        let first: char = self.peek()?;
        let start: SourcePosition = self.position;
        Some(match self.lex_token(first) {
            Ok(token) => Ok(Spanned::new(token, Span::new(start, self.position))),
            Err(kind) => {
                let span: Span = Span::new(start, self.position);
                // Nothing after a lexical error can be trusted, so the lexer ends here.
                self.advance(self.remaining.len());
                Err(ParseError::new(kind, span))
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::FieldChain;
    use super::Lexer;
    use super::SpannedToken;
    use super::Token;
    use crate::error::ParseError;
    use crate::error::ParseErrorKind;
    use crate::span::SourcePosition;
    use crate::span::Span;
    use crate::span::Spanned;
    use crate::symbol::Symbol;
    use carbide_ast::LiteralValue;
    use smol_str::SmolStr;

    fn tokens(source: &str) -> Vec<Token> {
        Lexer::new(source)
            .map(|result: Result<SpannedToken, ParseError>| result.unwrap().item().clone())
            .collect()
    }

    fn first_error(source: &str) -> ParseError {
        Lexer::new(source).find_map(Result::err).unwrap()
    }

    fn symbol(text: &str) -> Token {
        Token::Symbol(Symbol::new(text).unwrap())
    }

    fn string(text: &str) -> Token {
        Token::Literal(LiteralValue::String(SmolStr::new(text)))
    }

    #[test]
    fn test_empty_and_trivia_only_input() {
        assert_eq!(tokens(""), Vec::new());
        assert_eq!(tokens("  \n\t\r\n"), Vec::new());
        assert_eq!(tokens("# only a comment"), Vec::new());
        assert_eq!(tokens("# one\n  # two\n"), Vec::new());
    }

    #[test]
    fn test_single_token() {
        assert_eq!(tokens("x"), vec![symbol("x")]);
    }

    #[test]
    fn test_many_tokens() {
        let expected: Vec<Token> = vec![
            Token::OpenParenthesis,
            symbol("+"),
            symbol("x"),
            Token::Literal(LiteralValue::I32(-1)),
            Token::Literal(LiteralValue::Bool(true)),
            Token::Literal(LiteralValue::Bool(false)),
            Token::CloseParenthesis,
        ];
        assert_eq!(tokens("(+ x -1i32 true false)"), expected);
    }

    #[test]
    fn test_comments_end_lines() {
        assert_eq!(tokens("a # (b \"\nc"), vec![symbol("a"), symbol("c")]);
        assert_eq!(tokens("# only a comment"), vec![]);
    }

    #[test]
    fn test_only_whitespace_and_parentheses_end_words() {
        for word in ["a#b", "don't", "a\"b\"c", "a'b'"] {
            let error: ParseError = Lexer::new(word).next().unwrap().unwrap_err();
            assert_eq!(error.kind(), &ParseErrorKind::InvalidName(SmolStr::new(word)), "{word}");
        }
        assert_eq!(
            tokens("(a)(b)"),
            vec![
                Token::OpenParenthesis,
                symbol("a"),
                Token::CloseParenthesis,
                Token::OpenParenthesis,
                symbol("b"),
                Token::CloseParenthesis
            ]
        );
    }

    #[test]
    fn test_string_literals() {
        assert_eq!(tokens(r#""""#), vec![string("")]);
        assert_eq!(tokens(r##""# not a comment""##), vec![string("# not a comment")]);
        assert_eq!(tokens(r#""a\"b\n""#), vec![string("a\"b\n")]);
        assert_eq!(tokens(r#"a "b" c"#), vec![symbol("a"), string("b"), symbol("c")]);
    }

    #[test]
    fn test_character_literals() {
        let expected: Vec<Token> = ['a', '\n', '\'', '(']
            .into_iter()
            .map(|character: char| Token::Literal(LiteralValue::Char(character)))
            .collect();
        assert_eq!(tokens(r"'a' '\n' '\'' '('"), expected);
    }

    #[test]
    fn test_spans_track_lines_and_columns() {
        let spans: Vec<Span> = Lexer::new("(é\n  \"a\")")
            .map(|result: Result<SpannedToken, ParseError>| result.unwrap().span())
            .collect();
        let span: fn((u32, u32), (u32, u32)) -> Span = |start: (u32, u32), end: (u32, u32)| {
            Span::new(SourcePosition::new(start.0, start.1), SourcePosition::new(end.0, end.1))
        };
        let expected: Vec<Span> = vec![
            span((1, 1), (1, 2)),
            span((1, 2), (1, 3)),
            span((2, 3), (2, 6)),
            span((2, 6), (2, 7)),
        ];
        assert_eq!(spans, expected);
    }

    #[test]
    fn test_lexical_errors() {
        let cases: [(&str, ParseErrorKind); 10] = [
            ("\"abc", ParseErrorKind::UnterminatedString),
            ("\"abc\n\"", ParseErrorKind::UnterminatedString),
            ("\"abc\\\n\"", ParseErrorKind::InvalidEscape(SmolStr::new("\\"))),
            ("\"abc\\\"", ParseErrorKind::UnterminatedString),
            ("'a", ParseErrorKind::UnterminatedCharacter),
            ("''", ParseErrorKind::CharacterLiteralLength),
            ("'ab'", ParseErrorKind::CharacterLiteralLength),
            (r#""\q""#, ParseErrorKind::InvalidEscape(SmolStr::new("\\q"))),
            ("12", ParseErrorKind::MissingNumberSuffix(SmolStr::new("12"))),
            ("[", ParseErrorKind::InvalidName(SmolStr::new("["))),
        ];
        for (source, expected) in cases {
            assert_eq!(first_error(source).kind(), &expected, "{source}");
        }
    }

    fn located(text: &str, start: u32, end: u32) -> Spanned<Symbol> {
        let span: Span = Span::new(SourcePosition::new(1, start), SourcePosition::new(1, end));
        Spanned::new(Symbol::new(text).unwrap(), span)
    }

    #[test]
    fn test_field_access_with_one_field() {
        let expected: Token = Token::FieldAccess {
            instance: located("é", 1, 2),
            fields: FieldChain::new(located("x", 3, 4), Vec::new()),
        };
        assert_eq!(tokens("é.x"), vec![expected]);
    }

    #[test]
    fn test_field_access_with_many_fields() {
        let expected: Token = Token::FieldAccess {
            instance: located("line", 1, 5),
            fields: FieldChain::new(located("start", 6, 11), vec![located("x", 12, 13)]),
        };
        assert_eq!(tokens("line.start.x"), vec![expected]);
    }

    #[test]
    fn test_dot_in_a_number_is_not_field_access() {
        assert_eq!(tokens("-1.5f64"), vec![Token::Literal(LiteralValue::F64(-1.5))]);
    }

    #[test]
    fn test_non_finite_float_literals() {
        assert_eq!(
            tokens("Float64_INFINITY -Float32_INFINITY +Float64_INFINITY"),
            vec![
                Token::Literal(LiteralValue::F64(f64::INFINITY)),
                Token::Literal(LiteralValue::F32(f32::NEG_INFINITY)),
                Token::Literal(LiteralValue::F64(f64::INFINITY)),
            ]
        );
    }

    #[test]
    fn test_malformed_field_access() {
        for word in [
            ".", ".x", "x.", "a..b", "a.1i32", "a.true", "false.a", "a.[", ".5f64", "a.b..c", "a.b.", "a.b.true",
        ] {
            let expected: ParseErrorKind = ParseErrorKind::InvalidName(SmolStr::new(word));
            assert_eq!(first_error(word).kind(), &expected, "{word}");
        }
    }

    #[test]
    fn test_literals_must_be_followed_by_a_separator() {
        for source in [r#""a"b"#, r#""a""b""#, "'a'b", "'a''b'", r##""a"#x"##] {
            let error: ParseError = first_error(source);
            assert_eq!(error.kind(), &ParseErrorKind::UnseparatedLiteral, "{source}");
            assert_eq!(error.span().start(), SourcePosition::START, "{source}");
        }
        let literal_end: SourcePosition = SourcePosition::new(1, 4);
        assert_eq!(first_error(r#""a"b"#).span().end(), literal_end);
        assert_eq!(
            tokens("(\"a\") 'b'\t\"c\"\n'd'"),
            vec![
                Token::OpenParenthesis,
                string("a"),
                Token::CloseParenthesis,
                Token::Literal(LiteralValue::Char('b')),
                string("c"),
                Token::Literal(LiteralValue::Char('d')),
            ]
        );
    }

    #[test]
    fn test_literals_may_not_contain_line_breaks() {
        for line_break in ["\n", "\r\n"] {
            let string_error: ParseError = first_error(&format!("\"two{line_break}lines\""));
            assert_eq!(string_error.kind(), &ParseErrorKind::UnterminatedString);
            assert_eq!(string_error.span().start(), SourcePosition::START);
            let character_error: ParseError = first_error(&format!("'{line_break}'"));
            assert_eq!(character_error.kind(), &ParseErrorKind::UnterminatedCharacter);
        }
    }

    #[test]
    fn test_error_span_covers_only_the_malformed_token() {
        let span: fn(u32, u32) -> Span =
            |start: u32, end: u32| Span::new(SourcePosition::new(1, start), SourcePosition::new(1, end));
        let cases: [(&str, Span); 4] = [
            ("12 ok", span(1, 3)),
            ("ok \"abc def", span(4, 12)),
            (r#"ok "a\q" tail"#, span(4, 8)),
            ("'ab' tail", span(1, 5)),
        ];
        for (source, expected) in cases {
            assert_eq!(first_error(source).span(), expected, "{source}");
        }
    }

    #[test]
    fn test_error_location_and_termination() {
        let mut lexer: Lexer<'_> = Lexer::new("ok\n  12 ok");
        assert!(lexer.next().unwrap().is_ok());
        let error: ParseError = lexer.next().unwrap().unwrap_err();
        assert_eq!(error.span().start(), SourcePosition::new(2, 3));
        assert!(lexer.next().is_none());
    }
}

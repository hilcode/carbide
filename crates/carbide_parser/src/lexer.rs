use crate::error::ParseError;
use crate::error::ParseErrorKind;
use crate::literal::EscapeSequence;
use crate::literal::NumberLiteral;
use crate::span::SourcePosition;
use crate::span::Span;
use crate::span::Spanned;
use crate::span::LINE_BREAK;
use crate::symbol::Symbol;
use carbide_ast::LiteralValue;
use carbide_types::NameError;
use carbide_types::SourceWord;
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

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Spanned<Symbol>> {
        once(&self.first).chain(&self.further)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Token {
    OpenParenthesis,
    CloseParenthesis,
    Atom(Atom),
}

/// A piece of syntax that holds no other forms.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Atom {
    Literal(LiteralValue),
    Symbol(Symbol),
    /// A word such as `line.start.x`. The dot is pure syntax: it is neither part of a name nor
    /// an operator.
    FieldAccess {
        instance: Spanned<Symbol>,
        fields: FieldChain,
    },
}

/// The kinds of quoted literal.
#[derive(Debug, Clone, Copy)]
enum Quote {
    String,
    Character,
}

impl Quote {
    /// The character that both opens and closes the literal.
    const fn delimiter(self) -> char {
        match self {
            Self::String => '"',
            Self::Character => '\'',
        }
    }

    /// The error for a literal that is not closed on the line where it starts.
    const fn unterminated(self) -> ParseErrorKind {
        match self {
            Self::String => ParseErrorKind::UnterminatedString,
            Self::Character => ParseErrorKind::UnterminatedCharacter,
        }
    }
}

const FIELD_SEPARATOR: char = '.';
const BYTE_ORDER_MARK: char = '\u{FEFF}';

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
            self.advance(self.remaining.find(LINE_BREAK).unwrap_or(self.remaining.len()));
        }
    }

    /// Lexes the token that begins with `first`. An error covers the text consumed for the token, except
    /// that an invalid field access is located at its faulty part.
    fn lex_token(&mut self, first: char) -> Result<Token, ParseError> {
        let start: SourcePosition = self.position;
        let lexed: Result<Token, ParseErrorKind> = match first {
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
            BYTE_ORDER_MARK if self.position == SourcePosition::START => {
                self.advance(first.len_utf8());
                Err(ParseErrorKind::ByteOrderMark)
            }
            _ => return self.lex_word(),
        };
        lexed.map_err(|kind: ParseErrorKind| kind.at(Span::new(start, self.position)))
    }

    /// Lexes a quoted literal and returns its decoded contents, without the quotes. The literal
    /// must end on the line where it starts and be followed by whitespace, a parenthesis, or the
    /// end of the text, as a word is. Whatever was examined is consumed even when the literal is
    /// malformed, so that an error's span covers it.
    fn lex_quoted(&mut self, quote: Quote) -> Result<String, ParseErrorKind> {
        let delimiter_length: usize = quote.delimiter().len_utf8();
        let after_quote: &'source str = &self.remaining[delimiter_length..];
        let mut characters: Chars<'source> = after_quote.chars();
        let contents: Result<String, ParseErrorKind> = Self::decode_quoted(&mut characters, quote);
        self.advance(delimiter_length + after_quote.len() - characters.as_str().len());
        let contents: String = contents?;
        if self.peek().is_none_or(Self::ends_word) {
            Ok(contents)
        } else {
            Err(ParseErrorKind::UnseparatedLiteral)
        }
    }

    /// Decodes up to the closing quote, stopping without consuming it at the end of the line.
    fn decode_quoted(characters: &mut Chars<'_>, quote: Quote) -> Result<String, ParseErrorKind> {
        let mut contents: String = String::new();
        loop {
            if Self::starts_line_break(characters.as_str()) {
                return Err(quote.unterminated());
            }
            match characters.next() {
                None => return Err(quote.unterminated()),
                Some('\\') if Self::starts_line_break(characters.as_str()) => {
                    return Err(ParseErrorKind::InvalidEscape(SmolStr::new("\\")));
                }
                Some('\\') => contents.push(EscapeSequence::decode(characters)?),
                Some(character) if character == quote.delimiter() => return Ok(contents),
                Some(character) => contents.push(character),
            }
        }
    }

    /// Whether `text` starts with the end of a line, written as LF or as CRLF.
    fn starts_line_break(text: &str) -> bool {
        text.strip_prefix('\r').unwrap_or(text).starts_with(LINE_BREAK)
    }

    fn lex_string(&mut self) -> Result<Token, ParseErrorKind> {
        let contents: String = self.lex_quoted(Quote::String)?;
        Ok(Token::Atom(Atom::Literal(LiteralValue::String(SmolStr::new(contents)))))
    }

    fn lex_character(&mut self) -> Result<Token, ParseErrorKind> {
        let contents: String = self.lex_quoted(Quote::Character)?;
        let mut characters: Chars<'_> = contents.chars();
        match (characters.next(), characters.next()) {
            (Some(character), None) => Ok(Token::Atom(Atom::Literal(LiteralValue::Char(character)))),
            _ => Err(ParseErrorKind::CharacterLiteralLength),
        }
    }

    fn lex_word(&mut self) -> Result<Token, ParseError> {
        let length: usize = self.remaining.find(Self::ends_word).unwrap_or(self.remaining.len());
        let start: SourcePosition = self.position;
        let word: &str = self.advance(length);
        let span: Span = Span::new(start, self.position);
        if NumberLiteral::lacks_integer_digits(word) {
            return Err(ParseErrorKind::MissingIntegerDigits(SmolStr::new(word)).at(span));
        }
        match word.split_once(FIELD_SEPARATOR) {
            Some((instance, fields)) if !SourceWord::is_number(word) => {
                Self::split_field_access(start, instance, fields).map_err(|fault: Spanned<NameError>| {
                    let span: Span = fault.span();
                    ParseErrorKind::InvalidFieldAccess {
                        word: SmolStr::new(word),
                        reason: fault.into_item(),
                    }
                    .at(span)
                })
            }
            _ => Self::classify_word(word).map_err(|kind: ParseErrorKind| kind.at(span)),
        }
    }

    /// Splits a field access found at `start`, or says which of its parts is not a name, and why.
    fn split_field_access(start: SourcePosition, instance: &str, fields: &str) -> Result<Token, Spanned<NameError>> {
        let instance: Spanned<Symbol> = Self::locate_symbol(start, instance)?;
        let (first_text, further_texts): (&str, Option<&str>) = match fields.split_once(FIELD_SEPARATOR) {
            Some((first_text, further_texts)) => (first_text, Some(further_texts)),
            None => (fields, None),
        };
        let first: Spanned<Symbol> = Self::locate_field(&instance, first_text)?;
        let mut further: Vec<Spanned<Symbol>> = Vec::new();
        for text in further_texts
            .into_iter()
            .flat_map(|texts: &str| texts.split(FIELD_SEPARATOR))
        {
            let field: Spanned<Symbol> = Self::locate_field(further.last().unwrap_or(&first), text)?;
            further.push(field);
        }
        Ok(Token::Atom(Atom::FieldAccess {
            instance,
            fields: FieldChain::new(first, further),
        }))
    }

    /// The field spelled `text`, written after `previous` and a separator.
    fn locate_field(previous: &Spanned<Symbol>, text: &str) -> Result<Spanned<Symbol>, Spanned<NameError>> {
        Self::locate_symbol(previous.span().end().after(FIELD_SEPARATOR), text)
    }

    /// The symbol spelled `text`, which begins at `start`. An error is located where the symbol would be.
    fn locate_symbol(start: SourcePosition, text: &str) -> Result<Spanned<Symbol>, Spanned<NameError>> {
        let end: SourcePosition = text.chars().fold(start, SourcePosition::after);
        let span: Span = Span::new(start, end);
        match Symbol::new(text) {
            Ok(symbol) => Ok(Spanned::new(symbol, span)),
            Err(reason) => Err(Spanned::new(reason, span)),
        }
    }

    fn ends_word(character: char) -> bool {
        character.is_whitespace() || matches!(character, '(' | ')')
    }

    fn classify_word(word: &str) -> Result<Token, ParseErrorKind> {
        match SourceWord::bool_literal(word) {
            Some(value) => Ok(Token::Atom(Atom::Literal(LiteralValue::Bool(value)))),
            None if SourceWord::is_number(word) => {
                NumberLiteral::parse(word).map(|literal: LiteralValue| Token::Atom(Atom::Literal(literal)))
            }
            None => Ok(Token::Atom(Atom::Symbol(Symbol::new(word)?))),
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
            Err(error) => {
                // Nothing after a lexical error can be trusted, so the lexer ends here.
                self.remaining = "";
                Err(error)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Atom;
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
    use carbide_types::NameError;
    use smol_str::SmolStr;

    impl Token {
        fn all_in(source: &str) -> Vec<Self> {
            Lexer::new(source)
                .map(|result: Result<SpannedToken, ParseError>| result.unwrap().item().clone())
                .collect()
        }

        fn symbol(text: &str) -> Self {
            Self::Atom(Atom::Symbol(Symbol::of(text)))
        }

        fn string(text: &str) -> Self {
            Self::Atom(Atom::Literal(LiteralValue::String(SmolStr::new(text))))
        }
    }

    impl ParseError {
        fn first_in(source: &str) -> Self {
            Lexer::new(source).find_map(Result::err).unwrap()
        }
    }

    impl Spanned<Symbol> {
        fn located(text: &str, start: u32, end: u32) -> Self {
            let span: Span = Span::on_first_line(start, end);
            Self::new(Symbol::of(text), span)
        }
    }

    #[test]
    fn test_empty_and_trivia_only_input() {
        assert_eq!(Token::all_in(""), Vec::new());
        assert_eq!(Token::all_in("  \n\t\r\n"), Vec::new());
        assert_eq!(Token::all_in("# only a comment"), Vec::new());
        assert_eq!(Token::all_in("# one\n  # two\n"), Vec::new());
    }

    #[test]
    fn test_single_token() {
        assert_eq!(Token::all_in("x"), vec![Token::symbol("x")]);
    }

    #[test]
    fn test_many_tokens() {
        let expected: Vec<Token> = vec![
            Token::OpenParenthesis,
            Token::symbol("+"),
            Token::symbol("x"),
            Token::Atom(Atom::Literal(LiteralValue::I32(-1))),
            Token::Atom(Atom::Literal(LiteralValue::Bool(true))),
            Token::Atom(Atom::Literal(LiteralValue::Bool(false))),
            Token::CloseParenthesis,
        ];
        assert_eq!(Token::all_in("(+ x -1i32 true false)"), expected);
    }

    #[test]
    fn test_comments_end_lines() {
        assert_eq!(
            Token::all_in("a # (b \"\nc"),
            vec![Token::symbol("a"), Token::symbol("c")]
        );
    }

    #[test]
    fn test_lone_carriage_return_ends_a_word_but_not_a_comment() {
        assert_eq!(Token::all_in("a\rb"), vec![Token::symbol("a"), Token::symbol("b")]);
        assert_eq!(Token::all_in("# a\rb\nc"), vec![Token::symbol("c")]);
    }

    #[test]
    fn test_only_whitespace_and_parentheses_end_words() {
        for (word, character) in [("a#b", '#'), ("don't", '\''), ("a\"b\"c", '"'), ("a'b'", '\'')] {
            let error: ParseError = Lexer::new(word).next().unwrap().unwrap_err();
            assert_eq!(
                error.kind(),
                &ParseErrorKind::Name(NameError::InvalidCharacter {
                    name: word.into(),
                    character,
                }),
                "{word}"
            );
        }
        assert_eq!(
            Token::all_in("(a)(b)"),
            vec![
                Token::OpenParenthesis,
                Token::symbol("a"),
                Token::CloseParenthesis,
                Token::OpenParenthesis,
                Token::symbol("b"),
                Token::CloseParenthesis
            ]
        );
    }

    #[test]
    fn test_string_literals() {
        assert_eq!(Token::all_in(r#""""#), vec![Token::string("")]);
        assert_eq!(
            Token::all_in(r##""# not a comment""##),
            vec![Token::string("# not a comment")]
        );
        assert_eq!(Token::all_in(r#""a\"b\n""#), vec![Token::string("a\"b\n")]);
        assert_eq!(Token::all_in("\"a\rb\""), vec![Token::string("a\rb")]);
        assert_eq!(
            Token::all_in(r#"a "b" c"#),
            vec![Token::symbol("a"), Token::string("b"), Token::symbol("c")]
        );
    }

    #[test]
    fn test_character_literals() {
        let expected: Vec<Token> = ['a', '\n', '\'', '(']
            .into_iter()
            .map(|character: char| Token::Atom(Atom::Literal(LiteralValue::Char(character))))
            .collect();
        assert_eq!(Token::all_in(r"'a' '\n' '\'' '('"), expected);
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
    fn test_byte_order_mark_is_rejected_at_the_start_only() {
        let error: ParseError = ParseError::first_in("\u{FEFF}(a)");
        assert_eq!(error.kind(), &ParseErrorKind::ByteOrderMark);
        let expected_span: Span = Span::on_first_line(1, 2);
        assert_eq!(error.span(), expected_span);
        let later: ParseError = ParseError::first_in("a \u{FEFF}");
        assert_eq!(
            later.kind(),
            &ParseErrorKind::Name(NameError::InvalidCharacter {
                name: "\u{FEFF}".into(),
                character: '\u{FEFF}',
            })
        );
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
            (
                "[",
                ParseErrorKind::Name(NameError::InvalidCharacter {
                    name: "[".into(),
                    character: '[',
                }),
            ),
        ];
        for (source, expected) in cases {
            assert_eq!(ParseError::first_in(source).kind(), &expected, "{source}");
        }
    }

    #[test]
    fn test_field_access_with_one_field() {
        let expected: Token = Token::Atom(Atom::FieldAccess {
            instance: Spanned::located("é", 1, 2),
            fields: FieldChain::new(Spanned::located("x", 3, 4), Vec::new()),
        });
        assert_eq!(Token::all_in("é.x"), vec![expected]);
    }

    #[test]
    fn test_field_access_with_many_fields() {
        let expected: Token = Token::Atom(Atom::FieldAccess {
            instance: Spanned::located("line", 1, 5),
            fields: FieldChain::new(
                Spanned::located("start", 6, 11),
                vec![Spanned::located("point", 12, 17), Spanned::located("x", 18, 19)],
            ),
        });
        assert_eq!(Token::all_in("line.start.point.x"), vec![expected]);
    }

    #[test]
    fn test_dot_in_a_number_is_not_field_access() {
        assert_eq!(
            Token::all_in("-1.5f64"),
            vec![Token::Atom(Atom::Literal(LiteralValue::F64(-1.5)))]
        );
    }

    #[test]
    fn test_numbers_without_a_digit_before_the_point() {
        for word in [".5f64", "-.5f64", "+.5f32", ".5", ".5.x"] {
            let expected: ParseErrorKind = ParseErrorKind::MissingIntegerDigits(SmolStr::new(word));
            assert_eq!(ParseError::first_in(word).kind(), &expected, "{word}");
        }
    }

    #[test]
    fn test_malformed_field_access() {
        let number: fn(&str) -> NameError = |text: &str| NameError::Number(text.into());
        let invalid: fn(&str, char) -> NameError = |name: &str, character: char| NameError::InvalidCharacter {
            name: name.into(),
            character,
        };
        // The columns are those of the faulty part, which is empty where a name is missing.
        let cases: [(&str, NameError, (u32, u32)); 9] = [
            (".", NameError::Empty, (1, 1)),
            (".x", NameError::Empty, (1, 1)),
            ("x.", NameError::Empty, (3, 3)),
            ("a..b", NameError::Empty, (3, 3)),
            ("a.b..c", NameError::Empty, (5, 5)),
            ("a.1i32", number("1i32"), (3, 7)),
            ("a.[", invalid("[", '['), (3, 4)),
            ("a.b#c", invalid("b#c", '#'), (3, 6)),
            ("é#.x", invalid("é#", '#'), (1, 3)),
        ];
        for (word, reason, (start, end)) in cases {
            let expected: ParseErrorKind = ParseErrorKind::InvalidFieldAccess {
                word: word.into(),
                reason,
            };
            let error: ParseError = ParseError::first_in(word);
            assert_eq!(error.kind(), &expected, "{word}");
            assert_eq!(error.span(), Span::on_first_line(start, end), "{word}");
        }
    }

    #[test]
    fn test_literals_must_be_followed_by_a_separator() {
        for source in [r#""a"b"#, r#""a""b""#, "'a'b", "'a''b'", r##""a"#x"##] {
            let error: ParseError = ParseError::first_in(source);
            assert_eq!(error.kind(), &ParseErrorKind::UnseparatedLiteral, "{source}");
            assert_eq!(error.span().start(), SourcePosition::START, "{source}");
        }
        let literal_end: SourcePosition = SourcePosition::new(1, 4);
        assert_eq!(ParseError::first_in(r#""a"b"#).span().end(), literal_end);
        assert_eq!(
            Token::all_in("(\"a\") 'b'\t\"c\"\n'd'"),
            vec![
                Token::OpenParenthesis,
                Token::string("a"),
                Token::CloseParenthesis,
                Token::Atom(Atom::Literal(LiteralValue::Char('b'))),
                Token::string("c"),
                Token::Atom(Atom::Literal(LiteralValue::Char('d'))),
            ]
        );
    }

    #[test]
    fn test_literals_may_not_contain_line_breaks() {
        for line_break in ["\n", "\r\n"] {
            let string_error: ParseError = ParseError::first_in(&format!("\"two{line_break}lines\""));
            assert_eq!(string_error.kind(), &ParseErrorKind::UnterminatedString);
            assert_eq!(string_error.span().start(), SourcePosition::START);
            let character_error: ParseError = ParseError::first_in(&format!("'{line_break}'"));
            assert_eq!(character_error.kind(), &ParseErrorKind::UnterminatedCharacter);
            let escape_error: ParseError = ParseError::first_in(&format!("\"two\\{line_break}lines\""));
            assert_eq!(escape_error.kind(), &ParseErrorKind::InvalidEscape(SmolStr::new("\\")));
        }
    }

    #[test]
    fn test_error_span_covers_only_the_malformed_token() {
        let cases: [(&str, Span); 4] = [
            ("12 ok", Span::on_first_line(1, 3)),
            ("ok \"abc def", Span::on_first_line(4, 12)),
            (r#"ok "a\q" tail"#, Span::on_first_line(4, 8)),
            ("'ab' tail", Span::on_first_line(1, 5)),
        ];
        for (source, expected) in cases {
            assert_eq!(ParseError::first_in(source).span(), expected, "{source}");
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

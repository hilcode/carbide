use crate::error::FormDescription;
use crate::error::ParseError;
use crate::error::ParseErrorKind;
use crate::lexer::FieldChain;
use crate::lexer::Lexer;
use crate::lexer::SpannedToken;
use crate::lexer::Token;
use crate::nesting_limit::NestingLimit;
use crate::span::SourcePosition;
use crate::span::Span;
use crate::span::Spanned;
use crate::symbol::Symbol;
use carbide_ast::LiteralValue;

/// An S-expression that has not yet been given a meaning.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum FormKind {
    Literal(LiteralValue),
    Symbol(Symbol),
    /// `instance.field...`
    FieldAccess {
        instance: Spanned<Symbol>,
        fields: FieldChain,
    },
    List(Vec<Form>),
}

pub(crate) type Form = Spanned<FormKind>;

impl Form {
    pub(crate) fn description(&self) -> FormDescription {
        match self.item() {
            FormKind::Literal(_) => FormDescription::Literal,
            FormKind::Symbol(symbol) if symbol.keyword().is_some() => FormDescription::ReservedWord,
            FormKind::Symbol(_) => FormDescription::Name,
            FormKind::FieldAccess { .. } => FormDescription::FieldAccess,
            FormKind::List(items) if items.is_empty() => FormDescription::Unit,
            FormKind::List(_) => FormDescription::List,
        }
    }

    /// Nests the tokens of `source` into its top-level forms, which may nest as deeply as `limit` allows.
    pub(crate) fn read_all(source: &str, limit: NestingLimit) -> Result<Vec<Form>, ParseError> {
        let nesting_error: fn(NestingLimit, Span) -> ParseError =
            |maximum: NestingLimit, span: Span| ParseError::new(ParseErrorKind::NestingTooDeep { maximum }, span);
        let mut top_level: Vec<Form> = Vec::new();
        let mut open_lists: Vec<OpenList> = Vec::new();
        for token in Lexer::new(source) {
            let token: SpannedToken = token?;
            let span: Span = token.span();
            let completed: Form = match token.into_item() {
                Token::OpenParenthesis => {
                    if !limit.allows(open_lists.len() + 1) {
                        return Err(nesting_error(limit, span));
                    }
                    open_lists.push(OpenList::new(span));
                    continue;
                }
                Token::CloseParenthesis => open_lists
                    .pop()
                    .ok_or_else(|| ParseError::new(ParseErrorKind::UnexpectedClosingParenthesis, span))?
                    .close(span.end()),
                Token::Literal(literal) => Form::new(FormKind::Literal(literal), span),
                Token::Symbol(symbol) => Form::new(FormKind::Symbol(symbol), span),
                Token::FieldAccess { instance, fields } => {
                    if !limit.allows(fields.count()) {
                        return Err(nesting_error(limit, span));
                    }
                    Form::new(FormKind::FieldAccess { instance, fields }, span)
                }
            };
            match open_lists.last_mut() {
                Some(parent) => parent.items.push(completed),
                None => top_level.push(completed),
            }
        }
        match open_lists.pop() {
            Some(innermost) => Err(ParseError::new(ParseErrorKind::UnclosedList, innermost.opening)),
            None => Ok(top_level),
        }
    }
}

/// A list whose closing parenthesis has not been read yet.
struct OpenList {
    opening: Span,
    items: Vec<Form>,
}

impl OpenList {
    const fn new(opening: Span) -> Self {
        Self {
            opening,
            items: Vec::new(),
        }
    }

    fn close(self, end: SourcePosition) -> Form {
        Form::new(FormKind::List(self.items), Span::new(self.opening.start(), end))
    }
}

#[cfg(test)]
mod tests {
    use super::Form;
    use super::FormKind;
    use crate::error::FormDescription;
    use crate::error::ParseError;
    use crate::error::ParseErrorKind;
    use crate::nesting_limit::NestingLimit;
    use crate::span::SourcePosition;
    use crate::span::Span;

    fn read(source: &str) -> Result<Vec<Form>, ParseError> {
        Form::read_all(source, NestingLimit::DEFAULT)
    }

    fn nested(depth: usize) -> String {
        format!("{}x{}", "(".repeat(depth), ")".repeat(depth))
    }

    fn depth_of(form: &Form) -> usize {
        match form.item() {
            FormKind::List(items) => 1 + items.iter().map(depth_of).max().unwrap_or(0),
            _ => 0,
        }
    }

    #[test]
    fn test_empty_input() {
        assert_eq!(read(""), Ok(Vec::new()));
    }

    #[test]
    fn test_single_form_span_covers_whole_list() {
        let forms: Vec<Form> = read("(a\n b)").unwrap();
        assert_eq!(forms.len(), 1);
        let expected: Span = Span::new(SourcePosition::new(1, 1), SourcePosition::new(2, 4));
        assert_eq!(forms[0].span(), expected);
    }

    #[test]
    fn test_multiple_forms_and_descriptions() {
        let forms: Vec<Form> = read("1i32 x if x.y () (x)").unwrap();
        let descriptions: Vec<FormDescription> = forms.iter().map(Form::description).collect();
        assert_eq!(
            descriptions,
            vec![
                FormDescription::Literal,
                FormDescription::Name,
                FormDescription::ReservedWord,
                FormDescription::FieldAccess,
                FormDescription::Unit,
                FormDescription::List,
            ]
        );
    }

    #[test]
    fn test_deeply_nested_lists() {
        const DEPTH: usize = 200;
        let forms: Vec<Form> = read(&nested(DEPTH)).unwrap();
        assert_eq!(depth_of(&forms[0]), DEPTH);
    }

    #[test]
    fn test_nesting_beyond_the_limit_is_an_error() {
        let limit: NestingLimit = NestingLimit::new(3);
        assert!(Form::read_all(&nested(3), limit).is_ok());
        let error: ParseError = Form::read_all(&nested(4), limit).unwrap_err();
        assert_eq!(error.kind(), &ParseErrorKind::NestingTooDeep { maximum: limit });
        assert_eq!(error.span().start(), SourcePosition::new(1, 4));
        assert_eq!(
            error.to_string(),
            "1:4: Nesting is more than 3 levels deep (open lists, or fields chained in one field access)"
        );
    }

    #[test]
    fn test_field_chains_beyond_the_limit_are_an_error() {
        let limit: NestingLimit = NestingLimit::new(2);
        assert!(Form::read_all("(a.b.c)", limit).is_ok());
        let error: ParseError = Form::read_all("(a b.c.d.e)", limit).unwrap_err();
        assert_eq!(error.kind(), &ParseErrorKind::NestingTooDeep { maximum: limit });
        let span: Span = Span::new(SourcePosition::new(1, 4), SourcePosition::new(1, 11));
        assert_eq!(error.span(), span);
    }

    #[test]
    fn test_default_limit_stops_nesting_that_would_overflow_the_stack() {
        let error: ParseError = read(&nested(100_000)).unwrap_err();
        assert!(matches!(error.kind(), ParseErrorKind::NestingTooDeep { .. }));
    }

    #[test]
    fn test_unclosed_list_reports_innermost_opening() {
        let error: ParseError = read("(a\n  (b c)\n  (d").unwrap_err();
        assert_eq!(error.kind(), &ParseErrorKind::UnclosedList);
        assert_eq!(error.span().start(), SourcePosition::new(3, 3));
    }

    #[test]
    fn test_unexpected_closing_parenthesis() {
        let error: ParseError = read("(a))").unwrap_err();
        assert_eq!(error.kind(), &ParseErrorKind::UnexpectedClosingParenthesis);
        assert_eq!(error.span().start(), SourcePosition::new(1, 4));
    }

    #[test]
    fn test_lexical_error_is_propagated() {
        let error: ParseError = read("(a \"b").unwrap_err();
        assert_eq!(error.kind(), &ParseErrorKind::UnterminatedString);
    }
}

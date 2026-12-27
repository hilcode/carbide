use crate::error::ExpectedForm;
use crate::error::FormDescription;
use crate::error::FormUsage;
use crate::error::ParseError;
use crate::error::ParseErrorKind;
use crate::lexer::Atom;
use crate::lexer::Lexer;
use crate::lexer::SpannedToken;
use crate::lexer::Token;
use crate::span::Spanned;
use crate::symbol::NameOrConstructor;
use crate::symbol::Symbol;
use crate::tree::SpannedForest;
use crate::tree::SpannedForestBuilder;
use crate::tree::SpannedNode;
use carbide_tree::NodeLimit;
use carbide_types::Keyword;
use carbide_types::NameError;
use carbide_types::Span;
use carbide_types::TypeName;
use smallvec::SmallVec;
use smol_str::SmolStr;

/// An S-expression that has not yet been given a meaning. A list holds its items as the children of its node.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum FormKind {
    Atom(Atom),
    List,
}

pub(crate) type FormForest = SpannedForest<FormKind>;
pub(crate) type Form<'forms> = SpannedNode<'forms, FormKind>;
/// The forms inside a list.
pub(crate) type FormList<'forms> = SmallVec<[Form<'forms>; 4]>;

impl Form<'_> {
    pub(crate) fn description(self) -> FormDescription {
        match self.kind() {
            FormKind::Atom(Atom::Literal(_)) => FormDescription::Literal,
            FormKind::Atom(Atom::Symbol(symbol)) if symbol.keyword().is_some() => FormDescription::ReservedWord,
            FormKind::Atom(Atom::Symbol(_)) => FormDescription::Name,
            FormKind::Atom(Atom::FieldAccess { .. }) => FormDescription::FieldAccess,
            FormKind::List if self.is_leaf() => FormDescription::Void,
            FormKind::List => FormDescription::List,
        }
    }
}

impl<'forms> Form<'forms> {
    /// The reserved word this form is, if it is one.
    pub(crate) fn keyword(self) -> Option<Keyword> {
        match self.kind() {
            FormKind::Atom(Atom::Symbol(symbol)) => symbol.keyword(),
            _ => None,
        }
    }

    pub(crate) fn unexpected(self, expected: ExpectedForm) -> ParseError {
        ParseErrorKind::Expected {
            expected,
            found: self.description(),
        }
        .at(self.span())
    }

    pub(crate) fn malformed(self, usage: FormUsage) -> ParseError {
        ParseErrorKind::MalformedForm { usage }.at(self.span())
    }

    /// The first item of a list and the items after it, or `None` if this is not a list or is `()`.
    pub(crate) fn split_head(self) -> Option<(Self, FormList<'forms>)> {
        let mut items: FormList<'forms> = self.children().collect();
        if items.is_empty() {
            return None;
        }
        let head: Self = items.remove(0);
        Some((head, items))
    }

    pub(crate) fn list_items(self, usage: FormUsage) -> Result<FormList<'forms>, ParseError> {
        match self.kind() {
            FormKind::List => Ok(self.children().collect()),
            _ => Err(self.malformed(usage)),
        }
    }

    /// The elements of a list that must have exactly `LENGTH` of them.
    pub(crate) fn list_of<const LENGTH: usize>(self, usage: FormUsage) -> Result<[Self; LENGTH], ParseError> {
        <[Self; LENGTH]>::try_from(self.list_items(usage)?.as_slice()).map_err(|_| self.malformed(usage))
    }

    pub(crate) fn symbol(self, expected: ExpectedForm) -> Result<Spanned<Symbol>, ParseError> {
        let FormKind::Atom(Atom::Symbol(symbol)): &FormKind = self.kind() else {
            return Err(self.unexpected(expected));
        };
        Ok(Spanned::new(symbol.clone(), self.span()))
    }

    /// A name that is not qualified and satisfies the rules for its kind.
    pub(crate) fn name<Name: TryFrom<SmolStr, Error = NameError>>(
        self,
        expected: ExpectedForm,
    ) -> Result<Spanned<Name>, ParseError> {
        self.symbol(expected)?.unqualified_name()
    }

    pub(crate) fn name_or_constructor<Name: TryFrom<SmolStr, Error = NameError>>(
        self,
        expected: ExpectedForm,
    ) -> Result<NameOrConstructor<Name>, ParseError> {
        self.symbol(expected)?.name_or_constructor()
    }

    /// The name of a type, as written where a type is mentioned.
    pub(crate) fn type_name(self) -> Result<Spanned<TypeName>, ParseError> {
        self.name(ExpectedForm::TypeName)
    }
}

/// A list whose closing parenthesis has not been read yet.
struct OpenList {
    opening: Span,
    item_count: usize,
}

impl FormForest {
    /// Nests the tokens of `source` into its top-level forms. Lists may nest as deeply as memory allows: the
    /// open lists are kept on a stack of their own, not on the call stack. Fails once the forms need more nodes
    /// than `limit` allows.
    pub(crate) fn read_within(source: &str, limit: NodeLimit) -> Result<Self, ParseError> {
        let mut builder: SpannedForestBuilder<FormKind> = SpannedForestBuilder::new(limit);
        let mut open_lists: Vec<OpenList> = Vec::new();
        for token in Lexer::new(source) {
            let token: SpannedToken = token?;
            let span: Span = token.span();
            match token.into_item() {
                Token::OpenParenthesis => {
                    // Every open list becomes a node, so more of them than the limit allows can never fit.
                    if !limit.allows_another_after(open_lists.len()) {
                        return Err(ParseErrorKind::TooManyNodes.at(span));
                    }
                    open_lists.push(OpenList {
                        opening: span,
                        item_count: 0,
                    });
                    continue;
                }
                Token::CloseParenthesis => {
                    let list: OpenList = open_lists
                        .pop()
                        .ok_or_else(|| ParseErrorKind::UnexpectedClosingParenthesis.at(span))?;
                    let whole: Span = Span::new(list.opening.start(), span.end());
                    builder.push(FormKind::List, whole, list.item_count)?;
                }
                Token::Atom(atom) => builder.push(FormKind::Atom(atom), span, 0)?,
            }
            if let Some(parent) = open_lists.last_mut() {
                parent.item_count += 1;
            }
        }
        match open_lists.pop() {
            Some(innermost) => Err(ParseErrorKind::UnclosedList.at(innermost.opening)),
            None => Ok(builder.finish_forest()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Atom;
    use super::Form;
    use super::FormForest;
    use super::FormKind;
    use super::FormList;
    use crate::error::FormDescription;
    use crate::error::ParseError;
    use crate::error::ParseErrorKind;
    use carbide_tree::NodeLimit;
    use carbide_types::SourcePosition;
    use carbide_types::Span;

    impl Form<'_> {
        fn depth(self) -> usize {
            let mut deepest: usize = 0;
            let mut pending: Vec<(Form<'_>, usize)> = vec![(self, 1)];
            while let Some((current, depth)) = pending.pop() {
                deepest = deepest.max(depth);
                pending.extend(current.children().map(|child: Form<'_>| (child, depth + 1)));
            }
            deepest
        }
    }

    impl FormForest {
        /// Like `read_within`, with the largest limit there is.
        fn read(source: &str) -> Result<Self, ParseError> {
            Self::read_within(source, NodeLimit::MAXIMUM)
        }

        /// A symbol inside `depth` lists.
        fn nested_source(depth: usize) -> String {
            format!("{}x{}", "(".repeat(depth), ")".repeat(depth))
        }
    }

    #[test]
    fn test_empty_input() {
        assert!(FormForest::read("").unwrap().roots().is_empty());
    }

    #[test]
    fn test_single_form_span_covers_whole_list() {
        let forest: FormForest = FormForest::read("(a\n b)").unwrap();
        let roots: Vec<Form<'_>> = forest.roots();
        assert_eq!(roots.len(), 1);
        let expected: Span = Span::new(SourcePosition::new(1, 1), SourcePosition::new(2, 4));
        assert_eq!(roots[0].span(), expected);
        assert_eq!(roots[0].children().len(), 2);
    }

    #[test]
    fn test_multiple_forms_and_descriptions() {
        let forest: FormForest = FormForest::read("1i32 x if x.y () (x)").unwrap();
        let descriptions: Vec<FormDescription> = forest.roots().into_iter().map(Form::description).collect();
        assert_eq!(
            descriptions,
            vec![
                FormDescription::Literal,
                FormDescription::Name,
                FormDescription::ReservedWord,
                FormDescription::FieldAccess,
                FormDescription::Void,
                FormDescription::List,
            ]
        );
    }

    #[test]
    fn test_nested_lists_keep_their_items() {
        let forest: FormForest = FormForest::read("(a (b c) ((d)) e)").unwrap();
        let roots: Vec<Form<'_>> = forest.roots();
        let items: FormList<'_> = roots[0].children().collect();
        assert_eq!(items.len(), 4);
        assert_eq!(items[1].children().len(), 2);
        assert!(matches!(items[3].kind(), FormKind::Atom(Atom::Symbol(_))));
        assert_eq!(roots[0].depth(), 4);
    }

    #[test]
    fn test_nesting_has_no_limit() {
        const DEPTH: usize = 1_000_000;
        let forest: FormForest = FormForest::read(&FormForest::nested_source(DEPTH)).unwrap();
        assert_eq!(forest.roots()[0].depth(), DEPTH + 1);
    }

    #[test]
    fn test_unclosed_list_reports_innermost_opening() {
        let error: ParseError = FormForest::read("(a\n  (b c)\n  (d").unwrap_err();
        assert_eq!(error.kind(), &ParseErrorKind::UnclosedList);
        assert_eq!(error.span().start(), SourcePosition::new(3, 3));
    }

    #[test]
    fn test_unexpected_closing_parenthesis() {
        let error: ParseError = FormForest::read("(a))").unwrap_err();
        assert_eq!(error.kind(), &ParseErrorKind::UnexpectedClosingParenthesis);
        assert_eq!(error.span().start(), SourcePosition::new(1, 4));
    }

    #[test]
    fn test_lexical_error_is_propagated() {
        let error: ParseError = FormForest::read("(a \"b").unwrap_err();
        assert_eq!(error.kind(), &ParseErrorKind::UnterminatedString);
    }

    #[test]
    fn test_node_limit_counts_atoms_and_lists() {
        assert!(FormForest::read_within("(a (b) c)", NodeLimit::new(5)).is_ok());
        let error: ParseError = FormForest::read_within("(a (b) c)", NodeLimit::new(4)).unwrap_err();
        assert_eq!(error.kind(), &ParseErrorKind::TooManyNodes);
        let outer_list: Span = Span::on_first_line(1, 10);
        assert_eq!(error.span(), outer_list);
    }

    #[test]
    fn test_node_limit_bounds_the_lists_that_are_still_open() {
        let unclosed: ParseError = FormForest::read_within("((", NodeLimit::new(2)).unwrap_err();
        assert_eq!(unclosed.kind(), &ParseErrorKind::UnclosedList);
        let error: ParseError = FormForest::read_within("(((", NodeLimit::new(2)).unwrap_err();
        assert_eq!(error.kind(), &ParseErrorKind::TooManyNodes);
        assert_eq!(error.span().start(), SourcePosition::new(1, 3));
    }

    #[test]
    fn test_node_limit_applies_to_every_kind_of_atom() {
        for source in ["\"s\"", "a", "a.b"] {
            let error: ParseError = FormForest::read_within(source, NodeLimit::new(0)).unwrap_err();
            assert_eq!(error.kind(), &ParseErrorKind::TooManyNodes, "{source}");
        }
    }
}

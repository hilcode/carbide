use carbide_types::Span;

/// A piece of syntax together with the source text it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Spanned<Item> {
    item: Item,
    span: Span,
}

impl<Item> Spanned<Item> {
    pub(crate) const fn new(item: Item, span: Span) -> Self {
        Self { item, span }
    }

    #[must_use]
    pub const fn item(&self) -> &Item {
        &self.item
    }

    #[must_use]
    pub const fn span(&self) -> Span {
        self.span
    }

    pub(crate) fn into_item(self) -> Item {
        self.item
    }
}

#[cfg(test)]
mod tests {
    use super::Spanned;
    use carbide_types::Span;

    #[test]
    fn test_a_spanned_item_keeps_its_span() {
        let span: Span = Span::on_first_line(2, 5);
        let spanned: Spanned<u8> = Spanned::new(5, span);
        assert_eq!(*spanned.item(), 5);
        assert_eq!(spanned.span(), span);
    }
}

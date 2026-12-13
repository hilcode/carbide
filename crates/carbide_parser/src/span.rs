use std::fmt::Display;
use std::fmt::Formatter;
use std::fmt::Result as FmtResult;

/// A place in source text. Lines and columns start at 1; columns count characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct SourcePosition {
    line: u32,
    column: u32,
}

impl SourcePosition {
    pub const START: Self = Self { line: 1, column: 1 };

    #[must_use]
    pub const fn new(line: u32, column: u32) -> Self {
        Self { line, column }
    }

    #[must_use]
    pub const fn line(self) -> u32 {
        self.line
    }

    #[must_use]
    pub const fn column(self) -> u32 {
        self.column
    }

    /// The position immediately after `character`, when `character` is found at this position.
    #[must_use]
    pub fn after(self, character: char) -> Self {
        if character == '\n' {
            Self::new(self.line.saturating_add(1), 1)
        } else {
            Self::new(self.line, self.column.saturating_add(1))
        }
    }
}

impl Display for SourcePosition {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        write!(formatter, "{}:{}", self.line, self.column)
    }
}

/// A region of source text, from `start` up to but excluding `end`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    start: SourcePosition,
    end: SourcePosition,
}

impl Span {
    #[must_use]
    pub const fn new(start: SourcePosition, end: SourcePosition) -> Self {
        Self { start, end }
    }

    #[must_use]
    pub const fn start(self) -> SourcePosition {
        self.start
    }

    #[must_use]
    pub const fn end(self) -> SourcePosition {
        self.end
    }
}

impl Display for Span {
    /// Shows where the region starts, which is how error messages refer to it.
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        write!(formatter, "{}", self.start)
    }
}

/// A piece of syntax together with the source text it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spanned<Item> {
    item: Item,
    span: Span,
}

impl<Item> Spanned<Item> {
    #[must_use]
    pub const fn new(item: Item, span: Span) -> Self {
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

    /// Reinterprets the item while keeping its place in the source.
    pub(crate) fn map<Mapped>(self, interpret: impl FnOnce(Item) -> Mapped) -> Spanned<Mapped> {
        Spanned::new(interpret(self.item), self.span)
    }
}

#[cfg(test)]
mod tests {
    use super::SourcePosition;
    use super::Span;
    use super::Spanned;

    #[test]
    fn test_position_advances_by_column_and_line() {
        let start: SourcePosition = SourcePosition::START;
        assert_eq!(start.after('a'), SourcePosition::new(1, 2));
        assert_eq!(start.after('é'), SourcePosition::new(1, 2));
        assert_eq!(start.after('a').after('\n'), SourcePosition::new(2, 1));
    }

    #[test]
    fn test_span_accessors_and_display() {
        let span: Span = Span::new(SourcePosition::new(3, 7), SourcePosition::new(4, 2));
        assert_eq!(span.start().line(), 3);
        assert_eq!(span.start().column(), 7);
        assert_eq!(span.end(), SourcePosition::new(4, 2));
        assert_eq!(span.to_string(), "3:7");
        let spanned: Spanned<u8> = Spanned::new(5, span);
        assert_eq!(*spanned.item(), 5);
        assert_eq!(spanned.span(), span);
        assert_eq!(spanned.map(u32::from), Spanned::new(5_u32, span));
    }
}

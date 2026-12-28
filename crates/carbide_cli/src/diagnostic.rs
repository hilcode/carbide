use carbide_checker::CheckError;
use carbide_compiler::CompileError;
use carbide_parser::ParseError;
use carbide_types::{ShownCharacter, Span, LINE_BREAK};
use std::fmt::{Display, Formatter, Result as FmtResult, Write};
use std::ops::Range;
use std::path::Path;
use unicode_width::UnicodeWidthStr;

/// Text as it is safe to show in a terminal: unprintable characters are written as escapes. This is for text that is
/// shown whole, such as a path.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Escaped<'text>(&'text str);

impl<'text> Escaped<'text> {
    pub(crate) const fn new(text: &'text str) -> Self {
        Self(text)
    }
}

impl Display for Escaped<'_> {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        self.0
            .chars()
            .try_for_each(|character: char| Display::fmt(&ShownCharacter::new(character), formatter))
    }
}

/// Where a piece of a `ShownText` ends.
#[derive(Debug, Clone, Copy, Default)]
struct PieceEnd {
    /// The offset of the byte of the text that follows the piece.
    byte_offset: usize,
    /// The column that the piece ends at, adding up the widths of the pieces one by one.
    column: usize,
}

/// Text as it is shown, made of one piece for each of its characters: the character itself, or its escape if it is
/// unprintable. A piece is shown whole or not at all.
#[derive(Debug)]
struct ShownText {
    text: String,
    piece_ends: Vec<PieceEnd>,
}

impl ShownText {
    /// `original` as it is shown. A tab is shown as `tab_piece` instead, if there is one.
    fn new(original: &str, tab_piece: Option<&str>) -> Self {
        let mut text: String = String::with_capacity(original.len());
        let mut piece_ends: Vec<PieceEnd> = Vec::new();
        let mut column: usize = 0;
        for character in original.chars() {
            let start: usize = text.len();
            match tab_piece {
                Some(tab_piece) if character == '\t' => text.push_str(tab_piece),
                // Writing to a `String` cannot fail.
                _ => write!(text, "{}", ShownCharacter::new(character)).expect("a `String` takes any text"),
            }
            column += text[start..].width();
            piece_ends.push(PieceEnd {
                byte_offset: text.len(),
                column,
            });
        }
        Self { text, piece_ends }
    }

    const fn piece_count(&self) -> usize {
        self.piece_ends.len()
    }

    /// The columns that all the pieces take.
    fn width(&self) -> usize {
        self.column_after(self.piece_count())
    }

    /// How many pieces end at or before `column`. Pieces that take no column are counted with the one before them.
    fn pieces_within(&self, column: usize) -> usize {
        self.piece_ends
            .partition_point(|piece_end: &PieceEnd| piece_end.column <= column)
    }

    /// The first piece that starts at or after `column`. A piece that takes no column, such as a combining mark, stays
    /// with the one before it: a text that is cut here never starts with it.
    fn first_piece_from(&self, column: usize) -> usize {
        if column == 0 {
            return 0;
        }
        let reaching_piece: usize = self
            .piece_ends
            .partition_point(|piece_end: &PieceEnd| piece_end.column < column);
        self.piece_ends
            .get(reaching_piece)
            .map_or(self.piece_count(), |piece_end: &PieceEnd| {
                self.pieces_within(piece_end.column)
            })
    }

    /// The column that the first `piece_count` pieces end at.
    fn column_after(&self, piece_count: usize) -> usize {
        self.end_of(piece_count).column
    }

    /// The text of the `pieces`.
    fn slice(&self, pieces: Range<usize>) -> &str {
        &self.text[self.end_of(pieces.start).byte_offset..self.end_of(pieces.end).byte_offset]
    }

    /// Where the first `piece_count` pieces end: at the very start, if there are none.
    fn end_of(&self, piece_count: usize) -> PieceEnd {
        self.piece_ends[..piece_count].last().copied().unwrap_or_default()
    }
}

/// Why a program could not be checked or run, and where in its source, if that is known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Diagnostic {
    message: String,
    span: Option<Span>,
}

impl Diagnostic {
    /// How many spaces stand for a tab in an excerpt. A terminal would move a tab to its next tab stop, so the room
    /// that it takes would depend on what precedes it, and the carets could not be lined up with it.
    const TAB_WIDTH: usize = 4;
    /// The most columns of a line that an excerpt shows.
    const EXCERPT_WIDTH: usize = 160;
    /// How many columns a cut excerpt shows before the region, if the line has that many.
    const LEAD_WIDTH: usize = 40;
    /// The most columns of a message that are shown.
    const MESSAGE_WIDTH: usize = 160;
    /// Stands for the part of a line or a message that is left out.
    const CUT_MARK: &'static str = "\u{2026}";

    pub(crate) const fn new(message: String, span: Option<Span>) -> Self {
        Self { message, span }
    }

    /// The diagnostic as `path:line:column: error: message`, followed by the line of `source` where it starts, with the
    /// region underlined. Of a long message, only the start and the end are shown. Without a span there is neither
    /// location nor excerpt.
    pub(crate) fn render(&self, program_path: &Path, source: &str) -> String {
        let program_name: String = program_path.display().to_string();
        let name: Escaped<'_> = Escaped::new(&program_name);
        let message: String = Self::shortened(&self.message);
        let Some(span): Option<Span> = self.span else {
            return format!("{name}: error: {message}");
        };
        let header: String = format!("{name}:{span}: error: {message}");
        let line_index: usize = span.start().line() as usize - 1;
        match source.split(LINE_BREAK).nth(line_index) {
            Some(line) => format!(
                "{header}\n{}",
                Self::excerpt(line.strip_suffix('\r').unwrap_or(line), span)
            ),
            None => header,
        }
    }

    /// `message`, escaped, with its middle left out if it is too wide. A message can quote source text of any length,
    /// and says what is wrong with it before or after the quote. A character, or its escape, is shown whole or not at
    /// all.
    fn shortened(message: &str) -> String {
        let shown: ShownText = ShownText::new(message, None);
        let width: usize = shown.width();
        if width <= Self::MESSAGE_WIDTH {
            return shown.text;
        }
        let half_width: usize = Self::MESSAGE_WIDTH / 2;
        let start_end: usize = shown.pieces_within(half_width);
        let end_start: usize = shown.first_piece_from(width - half_width);
        let start: &str = shown.slice(0..start_end);
        let end: &str = shown.slice(end_start..shown.piece_count());
        format!("{start}{}{end}", Self::CUT_MARK)
    }

    /// The first line of `span`, which is `line`, and carets under the part of it that the span covers. Of a long line,
    /// only a part around the start of the span is shown.
    fn excerpt(line: &str, span: Span) -> String {
        let number: String = span.start().line().to_string();
        let margin: String = " ".repeat(number.len());
        let shown: ShownText = ShownText::new(line, Some(&" ".repeat(Self::TAB_WIDTH)));
        let region_first_piece: usize = shown.piece_count().min(span.start().column() as usize - 1);
        let region_end_piece: usize = if span.end().line() == span.start().line() {
            shown.piece_count().min(span.end().column() as usize - 1)
        } else {
            shown.piece_count()
        };
        let shown_range: Range<usize> = Self::shown_pieces(&shown, region_first_piece);
        let left_mark: &str = if shown_range.start > 0 { Self::CUT_MARK } else { "" };
        let right_mark: &str = if shown_range.end < shown.piece_count() {
            Self::CUT_MARK
        } else {
            ""
        };
        let indent: String = " ".repeat(left_mark.width() + shown.slice(shown_range.start..region_first_piece).width());
        let underline_width: usize = shown
            .slice(region_first_piece..region_end_piece.min(shown_range.end))
            .width();
        let carets: String = "^".repeat(underline_width.max(1));
        let text: &str = shown.slice(shown_range);
        format!("{margin} |\n{number} | {left_mark}{text}{right_mark}\n{margin} | {indent}{carets}")
    }

    /// Which pieces of a line to show, for a region that starts at the piece `region_first_piece`.
    fn shown_pieces(shown: &ShownText, region_first_piece: usize) -> Range<usize> {
        // Summed piece by piece like the columns of the piece ends: joined text can be narrower, which would put the
        // region outside the part that is shown.
        let region_column: usize = shown.column_after(region_first_piece);
        let left_column: usize = region_column
            .saturating_sub(Self::LEAD_WIDTH)
            .min(shown.width().saturating_sub(Self::EXCERPT_WIDTH));
        shown.first_piece_from(left_column)..shown.pieces_within(left_column + Self::EXCERPT_WIDTH)
    }
}

impl From<ParseError> for Diagnostic {
    fn from(error: ParseError) -> Self {
        Self::new(error.kind().to_string(), Some(error.span()))
    }
}

impl From<CheckError> for Diagnostic {
    fn from(error: CheckError) -> Self {
        Self::new(error.kind().to_string(), Some(error.span()))
    }
}

impl From<CompileError> for Diagnostic {
    fn from(error: CompileError) -> Self {
        Self::new(error.to_string(), None)
    }
}

#[cfg(test)]
mod tests {
    use super::{Diagnostic, Escaped};
    use carbide_types::{SourcePosition, Span};
    use std::path::Path;

    impl Diagnostic {
        /// A diagnostic of the region from `start` to `end`, each a line and a column, as rendered for `source`.
        fn render_at(source: &str, start: (u32, u32), end: (u32, u32)) -> String {
            let span: Span = Span::new(SourcePosition::new(start.0, start.1), SourcePosition::new(end.0, end.1));
            Self::new("wrong".to_owned(), Some(span)).render(Path::new("a.cb"), source)
        }
    }

    #[test]
    fn test_escaping_leaves_printable_text_alone() {
        let text: &str = "\"a\" '\\' é 中 \u{200c}\u{200d}";
        assert_eq!(Escaped::new(text).to_string(), text);
        assert_eq!(Escaped::new("").to_string(), "");
    }

    #[test]
    fn test_escaping_unprintable_characters() {
        assert_eq!(
            Escaped::new("\u{1b}[2J\r\n\t\u{202e}").to_string(),
            "\\u{1b}[2J\\r\\n\\t\\u{202e}"
        );
    }

    #[test]
    fn test_without_a_span_there_is_no_excerpt() {
        let diagnostic: Diagnostic = Diagnostic::new("bad \u{7}".to_owned(), None);
        assert_eq!(
            diagnostic.render(Path::new("a\n.cb"), "(a)"),
            "a\\n.cb: error: bad \\u{7}"
        );
    }

    #[test]
    fn test_a_message_of_the_greatest_width_is_shown_whole() {
        let message: String = "a".repeat(160);
        let diagnostic: Diagnostic = Diagnostic::new(message.clone(), None);
        assert_eq!(
            diagnostic.render(Path::new("a.cb"), ""),
            format!("a.cb: error: {message}")
        );
    }

    #[test]
    fn test_a_long_message_is_cut_in_its_middle() {
        let diagnostic: Diagnostic = Diagnostic::new(format!("{}b{}", "a".repeat(80), "c".repeat(80)), None);
        let shown: String = format!("{}\u{2026}{}", "a".repeat(80), "c".repeat(80));
        assert_eq!(
            diagnostic.render(Path::new("a.cb"), ""),
            format!("a.cb: error: {shown}")
        );
    }

    #[test]
    fn test_a_cut_message_does_not_split_an_escape() {
        let diagnostic: Diagnostic = Diagnostic::new("\u{1b}".repeat(30), None);
        let escapes: String = "\\u{1b}".repeat(13);
        assert_eq!(
            diagnostic.render(Path::new("a.cb"), ""),
            format!("a.cb: error: {escapes}\u{2026}{escapes}")
        );
    }

    #[test]
    fn test_a_cut_message_does_not_start_with_a_combining_mark() {
        let (start, end): (String, String) = ("a".repeat(80), "c".repeat(80));
        let diagnostic: Diagnostic = Diagnostic::new(format!("{start}e\u{301}{end}"), None);
        assert_eq!(
            diagnostic.render(Path::new("a.cb"), ""),
            format!("a.cb: error: {start}\u{2026}{end}")
        );
    }

    #[test]
    fn test_the_region_of_the_span_is_underlined() {
        assert_eq!(
            Diagnostic::render_at("(a)\n(bcd e)\n", (2, 2), (2, 5)),
            "a.cb:2:2: error: wrong\n  |\n2 | (bcd e)\n  |  ^^^"
        );
    }

    #[test]
    fn test_the_margin_is_as_wide_as_the_line_number() {
        assert_eq!(
            Diagnostic::render_at(&format!("{}(bcd)", "\n".repeat(9)), (10, 2), (10, 5)),
            "a.cb:10:2: error: wrong\n   |\n10 | (bcd)\n   |  ^^^"
        );
    }

    #[test]
    fn test_a_span_of_several_lines_is_underlined_to_the_end_of_its_first() {
        assert!(Diagnostic::render_at("(match\r\n x)", (1, 2), (2, 3)).ends_with("1 | (match\n  |  ^^^^^"));
    }

    #[test]
    fn test_an_empty_region_gets_one_caret() {
        assert!(Diagnostic::render_at("", (1, 1), (1, 1)).ends_with("1 | \n  | ^"));
    }

    #[test]
    fn test_a_span_beyond_the_source_has_no_excerpt() {
        assert_eq!(Diagnostic::render_at("", (5, 1), (5, 2)), "a.cb:5:1: error: wrong");
    }

    #[test]
    fn test_a_line_of_the_greatest_width_is_shown_whole() {
        let line: String = "a".repeat(160);
        let rendered: String = Diagnostic::render_at(&line, (1, 160), (1, 161));
        assert!(rendered.ends_with(&format!("1 | {line}\n  | {}^", " ".repeat(159))));
    }

    #[test]
    fn test_a_long_line_is_cut_after_a_region_near_its_start() {
        let line: String = format!("(bad){}", "a".repeat(200));
        let rendered: String = Diagnostic::render_at(&line, (1, 2), (1, 5));
        assert!(rendered.ends_with(&format!("1 | (bad){}\u{2026}\n  |  ^^^", "a".repeat(155))));
    }

    #[test]
    fn test_a_long_line_is_cut_on_both_sides_of_a_region_in_its_middle() {
        let line: String = format!("{}bad{}", "a".repeat(200), "b".repeat(200));
        let rendered: String = Diagnostic::render_at(&line, (1, 201), (1, 204));
        let shown: String = format!("\u{2026}{}bad{}\u{2026}", "a".repeat(40), "b".repeat(117));
        assert!(rendered.ends_with(&format!("1 | {shown}\n  | {}^^^", " ".repeat(41))));
    }

    #[test]
    fn test_a_cut_line_does_not_start_with_a_combining_mark() {
        let line: String = format!("{}e\u{301}{}bad{}", "a".repeat(99), "a".repeat(40), "b".repeat(200));
        let rendered: String = Diagnostic::render_at(&line, (1, 142), (1, 145));
        let shown: String = format!("\u{2026}{}bad{}\u{2026}", "a".repeat(40), "b".repeat(117));
        assert!(rendered.ends_with(&format!("1 | {shown}\n  | {}^^^", " ".repeat(41))));
    }

    #[test]
    fn test_a_long_line_is_cut_before_a_region_at_its_end() {
        let line: String = format!("{}bad", "a".repeat(200));
        let rendered: String = Diagnostic::render_at(&line, (1, 201), (1, 204));
        let shown: String = format!("\u{2026}{}bad", "a".repeat(157));
        assert!(rendered.ends_with(&format!("1 | {shown}\n  | {}^^^", " ".repeat(158))));
    }

    #[test]
    fn test_carets_stop_where_the_excerpt_is_cut() {
        let line: String = "a".repeat(200);
        let rendered: String = Diagnostic::render_at(&line, (1, 1), (1, 201));
        assert!(rendered.ends_with(&format!("\u{2026}\n  | {}", "^".repeat(160))));
    }

    #[test]
    fn test_a_cut_does_not_split_a_wide_character() {
        let line: String = "\u{65e5}".repeat(100);
        let rendered: String = Diagnostic::render_at(&format!("a{line}"), (1, 1), (1, 2));
        assert!(rendered.ends_with(&format!("1 | a{}\u{2026}\n  | ^", "\u{65e5}".repeat(79))));
        let rendered: String = Diagnostic::render_at(&format!("{line}a"), (1, 101), (1, 102));
        let shown: String = format!("\u{2026}{}a", "\u{65e5}".repeat(79));
        assert!(rendered.ends_with(&format!("1 | {shown}\n  | {}^", " ".repeat(159))));
    }

    #[test]
    fn test_a_region_after_characters_that_are_narrower_when_joined_is_shown() {
        // A lam followed by an alef is drawn as one ligature, so the two are narrower together than apart.
        let line: String = format!("{}bad", "\u{644}\u{627}".repeat(200));
        let rendered: String = Diagnostic::render_at(&line, (1, 401), (1, 404));
        assert!(rendered.contains("bad\n"), "{rendered}");
        assert!(rendered.ends_with("^^^"), "{rendered}");
    }

    #[test]
    fn test_tabs_before_the_region_move_the_carets() {
        assert!(Diagnostic::render_at("\t\t)", (1, 3), (1, 4)).ends_with("1 |         )\n  |         ^"));
    }

    #[test]
    fn test_tabs_in_the_region_widen_the_carets() {
        assert!(Diagnostic::render_at("(a\tb\tc)", (1, 1), (1, 8)).ends_with("1 | (a    b    c)\n  | ^^^^^^^^^^^^^"));
    }

    #[test]
    fn test_wide_characters_take_two_columns() {
        assert!(Diagnostic::render_at("(日本)", (1, 2), (1, 4)).ends_with("|  ^^^^"));
        assert!(Diagnostic::render_at("(日本)", (1, 4), (1, 5)).ends_with("|      ^"));
    }

    #[test]
    fn test_escapes_in_the_excerpt_move_and_widen_the_carets() {
        assert!(
            Diagnostic::render_at("\u{1b}x\u{202e}", (1, 2), (1, 3)).ends_with("1 | \\u{1b}x\\u{202e}\n  |       ^")
        );
        assert!(Diagnostic::render_at("x\u{1b}", (1, 2), (1, 3)).ends_with("1 | x\\u{1b}\n  |  ^^^^^^"));
    }
}

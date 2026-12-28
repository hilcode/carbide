use icu_properties::props::{DefaultIgnorableCodePoint, JoinControl, VariationSelector};
use icu_properties::CodePointSetData;
use std::fmt::{Display, Formatter, Result as FmtResult, Write};

/// A character that must not be shown as it is, because a terminal would not show it, or would obey it: a control
/// character, a line or paragraph separator, an interlinear annotation character, or a character that Unicode says to
/// leave invisible if unsupported (`Default_Ignorable_Code_Point`), such as a text direction override or a filler. Of
/// the latter, the zero-width joiner and non-joiner are not among them, because names may need them (they are allowed
/// in names), and neither are variation selectors, which choose how the character before them looks, as in many emoji.
///
/// It is displayed as the escape that stands for it in a Carbide literal.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Unprintable(char);

impl Unprintable {
    /// `character`, if it is unprintable.
    pub(crate) fn new(character: char) -> Option<Self> {
        let unprintable: bool = character.is_control()
            || matches!(character, '\u{2028}'..='\u{2029}' | '\u{FFF9}'..='\u{FFFB}')
            || (CodePointSetData::new::<DefaultIgnorableCodePoint>().contains(character)
                && !CodePointSetData::new::<JoinControl>().contains(character)
                && !CodePointSetData::new::<VariationSelector>().contains(character));
        unprintable.then_some(Self(character))
    }
}

impl Display for Unprintable {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        match self.0 {
            '\n' => formatter.write_str("\\n"),
            '\r' => formatter.write_str("\\r"),
            '\t' => formatter.write_str("\\t"),
            '\0' => formatter.write_str("\\0"),
            character => write!(formatter, "\\u{{{:x}}}", u32::from(character)),
        }
    }
}

/// A character as it is safe to show in a terminal: itself, or its escape if it is unprintable.
#[derive(Debug, Clone, Copy)]
pub struct ShownCharacter(char);

impl ShownCharacter {
    #[must_use]
    pub const fn new(character: char) -> Self {
        Self(character)
    }
}

impl Display for ShownCharacter {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> FmtResult {
        match Unprintable::new(self.0) {
            Some(unprintable) => Display::fmt(&unprintable, formatter),
            None => formatter.write_char(self.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ShownCharacter, Unprintable};

    #[test]
    fn test_controls_and_direction_overrides_are_unprintable() {
        for character in [
            '\0',
            '\t',
            '\n',
            '\r',
            '\u{1b}',
            '\u{7f}',
            '\u{9b}',
            '\u{200b}',
            '\u{202e}',
            '\u{2028}',
            '\u{2066}',
            '\u{feff}',
            '\u{e0041}',
            '\u{34f}',
            '\u{115f}',
            '\u{2029}',
            '\u{3164}',
            '\u{fff9}',
            '\u{ffa0}',
        ] {
            assert!(Unprintable::new(character).is_some(), "{character:?}");
        }
    }

    #[test]
    fn test_other_characters_are_printable() {
        for character in [
            'a',
            ' ',
            '"',
            '\'',
            '\\',
            'é',
            '\u{301}',
            '中',
            '\u{a0}',
            '\u{3000}',
            '\u{200c}',
            '\u{200d}',
            '\u{600}',
            '\u{180b}',
            '\u{fe0f}',
            '\u{e0100}',
        ] {
            assert!(Unprintable::new(character).is_none(), "{character:?}");
        }
    }

    #[test]
    fn test_escapes() {
        for (character, escape) in [
            ('\n', "\\n"),
            ('\r', "\\r"),
            ('\t', "\\t"),
            ('\0', "\\0"),
            ('\u{7}', "\\u{7}"),
            ('\u{e0041}', "\\u{e0041}"),
        ] {
            let displayed: Option<String> =
                Unprintable::new(character).map(|unprintable: Unprintable| unprintable.to_string());
            assert_eq!(displayed.as_deref(), Some(escape), "{character:?}");
        }
    }

    #[test]
    fn test_only_unprintable_characters_are_shown_as_escapes() {
        let shown: String = ['a', '\u{1b}', '\u{200d}', '\n']
            .into_iter()
            .map(|character: char| ShownCharacter::new(character).to_string())
            .collect();
        assert_eq!(shown, "a\\u{1b}\u{200d}\\n");
    }
}

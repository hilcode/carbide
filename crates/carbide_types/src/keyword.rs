/// Defines `Keyword` from one table of variants and their text.
macro_rules! define_keywords {
    ($($variant:ident => $text:literal;)+) => {
        /// A word of the syntax, which therefore cannot name anything.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Keyword {
            $($variant),+
        }

        impl Keyword {
            #[cfg(test)]
            pub(crate) const ALL: [Self; [$(Self::$variant),+].len()] = [$(Self::$variant),+];

            /// The keyword written as `text`, if there is one.
            #[must_use]
            pub fn from_text(text: &str) -> Option<Self> {
                match text {
                    $($text => Some(Self::$variant),)+
                    _ => None,
                }
            }

            #[cfg(test)]
            pub(crate) const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
        }
    };
}

define_keywords! {
    NewType => "new-type";
    Struct => "struct";
    Enum => "enum";
    Function => "function";
    FunctionHost => "function-host";
    Let => "let";
    If => "if";
    Match => "match";
}

#[cfg(test)]
mod tests {
    use super::Keyword;

    #[test]
    fn test_keywords_round_trip_through_their_text() {
        for keyword in Keyword::ALL {
            assert_eq!(Keyword::from_text(keyword.as_str()), Some(keyword));
        }
        assert_eq!(Keyword::from_text("iffy"), None);
    }
}

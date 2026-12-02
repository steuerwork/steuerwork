//! Tax cases.

/// The name a user gives a tax case, such as "Freiberuflich 2026".
///
/// It is trimmed, not empty and at most [`CaseLabel::MAX_CHARS`]
/// characters long. The database checks the same rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaseLabel(String);

/// Why a text is not a valid case label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaseLabelError {
    /// Nothing but whitespace.
    Empty,
    /// More than [`CaseLabel::MAX_CHARS`] characters after trimming.
    TooLong,
}

impl CaseLabel {
    /// The most characters (Unicode scalar values) a label may have.
    pub const MAX_CHARS: usize = 100;

    /// Validates a label, removing surrounding whitespace.
    pub fn parse(text: &str) -> Result<Self, CaseLabelError> {
        let text = text.trim();
        if text.is_empty() {
            Err(CaseLabelError::Empty)
        } else if text.chars().count() > Self::MAX_CHARS {
            Err(CaseLabelError::TooLong)
        } else {
            Ok(Self(text.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_surrounding_whitespace() {
        assert_eq!(
            CaseLabel::parse("  Freiberuflich 2026\t").unwrap().as_str(),
            "Freiberuflich 2026"
        );
    }

    #[test]
    fn refuses_empty_and_blank_text() {
        assert_eq!(CaseLabel::parse(""), Err(CaseLabelError::Empty));
        assert_eq!(CaseLabel::parse(" \n\t "), Err(CaseLabelError::Empty));
    }

    #[test]
    fn counts_characters_not_bytes() {
        let longest = "ä".repeat(CaseLabel::MAX_CHARS);
        assert!(CaseLabel::parse(&longest).is_ok());
        let too_long = "ä".repeat(CaseLabel::MAX_CHARS + 1);
        assert_eq!(CaseLabel::parse(&too_long), Err(CaseLabelError::TooLong));
    }
}

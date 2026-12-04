//! The widths of the entry table's columns, as the user set them.
//!
//! Like a spreadsheet, columns have widths of their own, in CSS pixels.
//! The row number, Beleg-Nr., Zahlungsdatum and Betrag have fixed widths;
//! Beschreibung takes the rest of the content width, so the table starts
//! out exactly as wide as the content. Once Beschreibung has been widened
//! beyond that, it has a width of its own and the table becomes wider than
//! the content and scrolls sideways.
//!
//! A small script moves the column lines and writes the widths into a
//! cookie of their own; the server reads it and renders the widths, so
//! they hold across pages and reloads without the script running first.
//! Without a valid cookie, and without JavaScript, the defaults apply.

use std::convert::Infallible;

use axum::extract::FromRequestParts;
use axum::http::header;
use axum::http::request::Parts;

/// The cookie with the widths. A change in what its numbers mean needs a
/// new name: an earlier version kept shares of the table here under
/// `entry-columns`, which read as pixels would make columns far too wide.
const COOKIE: &str = "entry-column-widths";

/// The width of the row number column.
pub(super) const ROW_NUMBER: u16 = 72;

/// The width of the Storno column, which isn't movable.
pub(super) const STORNO: u16 = 104;

/// The least width of any data column. The script that moves the column
/// lines reads it from the table.
pub(super) const MIN: u16 = 64;

/// The most width of the three fixed data columns.
const MAX: u16 = 1_600;

/// The most width Beschreibung may be given.
const MAX_DESCRIPTION: u16 = 6_400;

/// The widths of Beleg-Nr., Zahlungsdatum and Betrag, and Beschreibung's
/// own width if it has been widened beyond the content width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct EntryColumns {
    pub(super) fixed: [u16; 3],
    pub(super) description: Option<u16>,
}

impl EntryColumns {
    /// Wide enough for a typical invoice number, a date with its column
    /// heading, and a large amount with its sign.
    pub(super) const DEFAULT: Self = Self {
        fixed: [136, 160, 136],
        description: None,
    };

    /// Reads the cookie's value, such as `136.120.136` or, with a widened
    /// Beschreibung, `136.120.136.900`. Anything else is refused, so a
    /// stale or edited cookie can't break the layout.
    fn parse(value: &str) -> Option<Self> {
        let parts: Vec<&str> = value.split('.').collect();
        let number = |part: &str, max: u16| -> Option<u16> {
            if part.is_empty() || part.len() > 4 || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse()
                .ok()
                .filter(|width| (MIN..=max).contains(width))
        };
        let (fixed, description) = match parts.as_slice() {
            [a, b, c] => ([*a, *b, *c], None),
            [a, b, c, d] => ([*a, *b, *c], Some(number(d, MAX_DESCRIPTION)?)),
            _ => return None,
        };
        Some(Self {
            fixed: [
                number(fixed[0], MAX)?,
                number(fixed[1], MAX)?,
                number(fixed[2], MAX)?,
            ],
            description,
        })
    }

    /// Whether Beschreibung has a width of its own, which may make the
    /// table wider than the content.
    pub(super) fn widened(&self) -> bool {
        self.description.is_some()
    }
}

impl Default for EntryColumns {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl<S: Send + Sync> FromRequestParts<S> for EntryColumns {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Infallible> {
        let columns = parts
            .headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(';'))
            .filter_map(|pair| pair.trim().split_once('='))
            .find(|(name, _)| *name == COOKIE)
            .and_then(|(_, value)| Self::parse(value));
        Ok(columns.unwrap_or(Self::DEFAULT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_leave_the_rest_to_beschreibung() {
        let columns = EntryColumns::DEFAULT;
        assert_eq!(columns.description, None);
        assert!(!columns.widened());
        assert!(columns.fixed.iter().all(|&width| width >= MIN));
    }

    #[test]
    fn widths_are_read_only_within_their_bounds() {
        assert_eq!(
            EntryColumns::parse("200.96.150"),
            Some(EntryColumns {
                fixed: [200, 96, 150],
                description: None
            })
        );
        assert_eq!(
            EntryColumns::parse("136.120.136.2400"),
            Some(EntryColumns {
                fixed: [136, 120, 136],
                description: Some(2_400)
            })
        );
        for value in [
            "",
            "136.120",
            "136.120.136.900.1",
            "63.120.136",
            "1601.120.136",
            "136.120.136.6401",
            "136.120.+136",
            "136.12O.136",
            "180.160.160.440.",
            "136,120,136",
        ] {
            assert_eq!(EntryColumns::parse(value), None, "{value:?}");
        }
    }
}

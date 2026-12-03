//! The widths of the entry table's columns, as the user set them.
//!
//! The table always spans the content width. Its first column, the row
//! number, takes a fixed share; the four data columns share the rest, in
//! tenths of a percent of the table's width. Dragging the line between two
//! columns, or moving it with the arrow keys, is done by a small script
//! that writes the widths into a cookie of their own; the server reads it
//! and renders the widths, so they hold across pages and reloads without
//! the script having to run first. Without a valid cookie, and without
//! JavaScript, the default widths apply.

use std::convert::Infallible;

use axum::extract::FromRequestParts;
use axum::http::header;
use axum::http::request::Parts;

const COOKIE: &str = "entry-columns";

/// The share of the row number column, in tenths of a percent.
pub(super) const ROW_NUMBER: u16 = 60;

/// The least a data column may take, in tenths of a percent. The script
/// that moves the column lines reads it from the table.
pub(super) const MIN: u16 = 80;

/// The widths of the four data columns (Beleg-Nr., Zahlungsdatum, Betrag,
/// Beschreibung), in tenths of a percent of the table's width. They add
/// up to the table's width without the row number column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct EntryColumns(pub(super) [u16; 4]);

impl EntryColumns {
    pub(super) const DEFAULT: Self = Self([180, 160, 160, 440]);

    /// Reads the cookie's value, such as `180.160.160.440`; anything that
    /// isn't four widths of at least the minimum adding up to the whole is
    /// refused, so a stale or edited cookie can't break the layout.
    fn parse(value: &str) -> Option<Self> {
        let mut widths = [0; 4];
        let mut parts = value.split('.');
        for width in &mut widths {
            let part = parts.next()?;
            if part.is_empty() || part.len() > 4 || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            *width = part.parse().ok().filter(|&width| width >= MIN)?;
        }
        let total: u16 = widths.iter().sum();
        (parts.next().is_none() && total == 1000 - ROW_NUMBER).then_some(Self(widths))
    }

    /// The widths for `<col width>`, such as `18.0%`. A presentational
    /// attribute rather than a style, so the CSP needs no inline styles.
    pub(super) fn percentages(&self) -> [String; 4] {
        self.0.map(percent)
    }
}

pub(super) fn percent(tenths: u16) -> String {
    format!("{}.{}%", tenths / 10, tenths % 10)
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
    fn the_default_fills_the_table() {
        let [a, b, c, d] = EntryColumns::DEFAULT.0;
        assert_eq!(ROW_NUMBER + a + b + c + d, 1000);
        assert!(EntryColumns::DEFAULT.0.iter().all(|&width| width >= MIN));
        assert_eq!(
            EntryColumns::DEFAULT.percentages(),
            ["18.0%", "16.0%", "16.0%", "44.0%"]
        );
        assert_eq!(percent(ROW_NUMBER), "6.0%");
        assert_eq!(percent(95), "9.5%");
    }

    #[test]
    fn widths_are_read_only_when_they_add_up() {
        assert_eq!(
            EntryColumns::parse("250.120.100.470"),
            Some(EntryColumns([250, 120, 100, 470]))
        );
        for value in [
            "",
            "180.160.160",
            "180.160.160.440.0",
            "181.160.160.440",
            "79.261.160.440",
            "180.160.160.+440",
            "180.160.160.44O",
            "18000.0.0.0",
            "180,160,160,440",
        ] {
            assert_eq!(EntryColumns::parse(value), None, "{value:?}");
        }
    }
}

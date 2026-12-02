//! Tax periods.
//!
//! A tax period is stored on its own, never derived from a date. The date
//! of a payment, a supply or an invoice can differ from the period it is
//! assessed in, and a rule decides how one maps to the other.

use std::fmt;

/// A calendar year used as a tax period, such as the Veranlagungszeitraum
/// of an EÜR.
///
/// Any four-digit year is a valid `TaxYear`. That says nothing about
/// whether SteuerWork has rules for it: a year without a rule snapshot is
/// unsupported, which is a different answer from invalid, and must be
/// blocked where rules are looked up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TaxYear(u16);

/// Why a number is not a tax year.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidTaxYear(pub i32);

impl TaxYear {
    /// The earliest year that can be represented.
    pub const MIN: u16 = 1000;
    /// The latest year that can be represented.
    pub const MAX: u16 = 9999;

    /// Accepts a four-digit calendar year.
    pub fn new(year: i32) -> Result<Self, InvalidTaxYear> {
        u16::try_from(year)
            .ok()
            .filter(|y| (Self::MIN..=Self::MAX).contains(y))
            .map(Self)
            .ok_or(InvalidTaxYear(year))
    }

    /// Reads a year written as exactly four ASCII digits, such as `2026`,
    /// ignoring surrounding whitespace. Signs, grouping and other digits
    /// are refused rather than guessed at.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.len() != 4 || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        text.parse().ok().and_then(|year| Self::new(year).ok())
    }

    pub fn get(self) -> u16 {
        self.0
    }
}

impl fmt::Display for TaxYear {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_four_digit_years() {
        assert_eq!(TaxYear::new(2026).unwrap().get(), 2026);
        assert_eq!(TaxYear::new(1000).unwrap().get(), 1000);
        assert_eq!(TaxYear::new(9999).unwrap().get(), 9999);
    }

    #[test]
    fn refuses_invalid_years() {
        for year in [i32::MIN, -2026, -1, 0, 26, 999, 10_000, 20_260, i32::MAX] {
            assert_eq!(TaxYear::new(year), Err(InvalidTaxYear(year)), "{year}");
        }
    }

    #[test]
    fn parses_four_digits_only() {
        assert_eq!(TaxYear::parse(" 2026\n"), TaxYear::new(2026).ok());
        assert_eq!(TaxYear::parse("1000"), TaxYear::new(1000).ok());
        for text in [
            "",
            "26",
            "0999",
            "+2026",
            "-2026",
            "2.026",
            "20260",
            "２０２６",
            "2026a",
        ] {
            assert_eq!(TaxYear::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn orders_chronologically() {
        assert!(TaxYear::new(2025).unwrap() < TaxYear::new(2026).unwrap());
    }

    #[test]
    fn displays_the_bare_year() {
        assert_eq!(TaxYear::new(2026).unwrap().to_string(), "2026");
    }
}

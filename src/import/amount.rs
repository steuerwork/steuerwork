//! Reading one amount cell of an imported table.
//!
//! Exports differ from what someone types into the entry form: they carry
//! a sign for money going out, a currency, and sometimes English number
//! format. The number itself is read by the same rules as the form
//! ([`crate::german::parse_amount`]); English format is read by swapping
//! the two separators first, so `1,234.50` follows exactly the rules of
//! `1.234,50`, and `12,50` is refused in English just as `12.50` is in
//! German.

use crate::domain::money::Eur;
use crate::german::{self, AmountError as FormAmountError};

/// How numbers are written in one import. It is chosen once per import,
/// never guessed per cell: `1.500` is 1500 euros in German, while in an
/// English export it would be a slip for 1.50, so a cell that reads in one
/// format proves nothing about the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NumberFormat {
    /// `1.234,50`
    #[default]
    German,
    /// `1,234.50`
    English,
}

impl NumberFormat {
    fn other(self) -> Self {
        match self {
            Self::German => Self::English,
            Self::English => Self::German,
        }
    }
}

/// Why a cell is not an amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AmountError {
    /// Nothing but whitespace.
    Empty,
    /// Not written like an amount in either format.
    Format,
    /// Not an amount in the chosen format, but one in the other, such as
    /// `12.50` read as German.
    OtherFormat,
    /// Names a currency other than the euro, such as `12.50 USD`.
    NotEuro,
    /// Too many digits to represent.
    TooLarge,
}

/// Reads a signed amount in euros from one cell, such as `-1.234,50 €`,
/// `1.234,50-`, `EUR 12` or `+12,50`.
///
/// A leading `-`, `−` (minus sign) or `+`, or a trailing `-` as some
/// banks write it, gives the sign; at most one sign is allowed. `€` or
/// `EUR` may stand before or after the number. Any other currency symbol
/// or three-letter code is refused as [`AmountError::NotEuro`]; formulas
/// and other text are refused as [`AmountError::Format`].
pub fn read_amount(text: &str, format: NumberFormat) -> Result<Eur, AmountError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(AmountError::Empty);
    }
    let (negative, number) = split_sign_and_currency(text)?;
    let magnitude = match read_magnitude(number, format) {
        Ok(magnitude) => magnitude,
        Err(FormAmountError::TooLarge) => return Err(AmountError::TooLarge),
        Err(_) if read_magnitude(number, format.other()).is_ok() => {
            return Err(AmountError::OtherFormat);
        }
        Err(_) => return Err(AmountError::Format),
    };
    if negative {
        magnitude.checked_neg().map_err(|_| AmountError::TooLarge)
    } else {
        Ok(magnitude)
    }
}

fn read_magnitude(number: &str, format: NumberFormat) -> Result<Eur, FormAmountError> {
    match format {
        NumberFormat::German => german::parse_amount(number),
        NumberFormat::English => {
            let swapped: String = number
                .chars()
                .map(|c| match c {
                    '.' => ',',
                    ',' => '.',
                    other => other,
                })
                .collect();
            german::parse_amount(&swapped)
        }
    }
}

/// Removes the sign and a euro marker around the number and returns
/// whether the amount is negative.
fn split_sign_and_currency(text: &str) -> Result<(bool, &str), AmountError> {
    let mut rest = text;
    let mut sign = None;
    rest = take_leading_sign(rest, &mut sign)?;
    rest = strip_euro(rest);
    rest = take_leading_sign(rest, &mut sign)?;
    if let Some(before) = rest.strip_suffix('-') {
        set_sign(&mut sign, true)?;
        rest = strip_euro(before);
    }
    if names_other_currency(rest) {
        return Err(AmountError::NotEuro);
    }
    if rest.is_empty() {
        return Err(AmountError::Format);
    }
    Ok((sign.unwrap_or(false), rest))
}

fn take_leading_sign<'a>(text: &'a str, sign: &mut Option<bool>) -> Result<&'a str, AmountError> {
    for (prefix, negative) in [("-", true), ("\u{2212}", true), ("+", false)] {
        if let Some(rest) = text.strip_prefix(prefix) {
            set_sign(sign, negative)?;
            return Ok(rest.trim_start());
        }
    }
    Ok(text)
}

fn set_sign(sign: &mut Option<bool>, negative: bool) -> Result<(), AmountError> {
    if sign.replace(negative).is_some() {
        return Err(AmountError::Format);
    }
    Ok(())
}

/// Strips one `€` or `EUR` (any case) at either end.
fn strip_euro(text: &str) -> &str {
    let text = text.trim();
    let text = text.strip_prefix('€').map_or(text, str::trim_start);
    let text = text.strip_suffix('€').map_or(text, str::trim_end);
    let upper = |part: &str| part.eq_ignore_ascii_case("EUR");
    let text = match text.get(..3) {
        Some(prefix) if upper(prefix) => text[3..].trim_start(),
        _ => text,
    };
    match text.len().checked_sub(3).and_then(|at| text.get(at..)) {
        Some(suffix) if upper(suffix) => text[..text.len() - 3].trim_end(),
        _ => text,
    }
}

/// Whether a currency symbol or an ISO 4217 code (three capital letters)
/// is left once the euro markers are gone.
fn names_other_currency(text: &str) -> bool {
    const SYMBOLS: &str = "$£¥¢₣₤₦₩₪₫₭₮₱₲₴₵₸₹₺₼₽₾₿";
    if text.chars().any(|c| SYMBOLS.contains(c)) {
        return true;
    }
    let code = |part: &str| part.len() == 3 && part.bytes().all(|b| b.is_ascii_uppercase());
    let first = text.get(..3).filter(|part| code(part));
    let last = text
        .len()
        .checked_sub(3)
        .and_then(|at| text.get(at..))
        .filter(|part| code(part));
    first.is_some() || last.is_some()
}

/// An amount read from a number a spreadsheet document stores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoredAmount {
    pub value: Eur,
    /// The number had more than two decimal places and was rounded.
    pub rounded: bool,
}

/// Reads an amount from the exact decimal text a spreadsheet document
/// stores behind a number or currency cell, such as `-1234.5` (see
/// [`crate::import::table::Value::Number`]), with the currency the cell
/// names, if any.
///
/// The number format of the import doesn't matter here: the stored text
/// always has a full stop before the decimals and no thousands
/// separators. More than two decimal places, as a formula such as
/// `=A1*1,19` leaves, are rounded to cents half away from zero, which is
/// what the cell shows with two decimals.
pub fn read_stored(decimal: &str, currency: Option<&str>) -> Result<StoredAmount, AmountError> {
    if currency.is_some_and(|code| !code.eq_ignore_ascii_case("EUR")) {
        return Err(AmountError::NotEuro);
    }
    let (negative, digits) = match decimal.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, decimal),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let all_digits = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || !all_digits(whole) || !all_digits(fraction) {
        return Err(AmountError::Format);
    }
    let digit = |index: usize| {
        fraction
            .as_bytes()
            .get(index)
            .map_or(0, |&b| i64::from(b - b'0'))
    };
    let mut cents: i64 = 0;
    for b in whole.bytes().chain([b'0'; 2]) {
        cents = cents
            .checked_mul(10)
            .and_then(|cents| cents.checked_add(i64::from(b - b'0')))
            .ok_or(AmountError::TooLarge)?;
    }
    cents += digit(0) * 10 + digit(1);
    if digit(2) >= 5 {
        cents = cents.checked_add(1).ok_or(AmountError::TooLarge)?;
    }
    let value = Eur::from_cents(if negative { -cents } else { cents });
    Ok(StoredAmount {
        value,
        rounded: fraction.trim_end_matches('0').len() > 2,
    })
}

/// Writes a stored decimal such as `-1234.5678` the German way, with every
/// decimal place: `−1.234,5678 €`.
pub fn format_stored(decimal: &str) -> String {
    let (sign, digits) = match decimal.strip_prefix('-') {
        Some(digits) => ("−", digits),
        None => ("", decimal),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let mut grouped = String::new();
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(digit);
    }
    if fraction.is_empty() {
        format!("{sign}{grouped}\u{a0}€")
    } else {
        format!("{sign}{grouped},{fraction}\u{a0}€")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cents(text: &str, format: NumberFormat) -> Result<i64, AmountError> {
        read_amount(text, format).map(Eur::cents)
    }

    fn de(text: &str) -> Result<i64, AmountError> {
        cents(text, NumberFormat::German)
    }

    fn en(text: &str) -> Result<i64, AmountError> {
        cents(text, NumberFormat::English)
    }

    #[test]
    fn reads_german_amounts_like_the_form() {
        assert_eq!(de("1.234,50"), Ok(123_450));
        assert_eq!(de("12,5"), Ok(1250));
        assert_eq!(de("1.234"), Ok(123_400));
        assert_eq!(de("7"), Ok(700));
    }

    #[test]
    fn reads_english_amounts_by_the_mirrored_rules() {
        assert_eq!(en("1,234.50"), Ok(123_450));
        assert_eq!(en("12.5"), Ok(1250));
        assert_eq!(en("1,234"), Ok(123_400));
        assert_eq!(en("7"), Ok(700));
    }

    #[test]
    fn reads_signs_before_and_after_the_number() {
        assert_eq!(de("-12,50"), Ok(-1250));
        assert_eq!(de("\u{2212}12,50"), Ok(-1250));
        assert_eq!(de("+12,50"), Ok(1250));
        assert_eq!(de("12,50-"), Ok(-1250));
        assert_eq!(de(" - 12,50 "), Ok(-1250));
        assert_eq!(en("-1,234.50"), Ok(-123_450));
    }

    #[test]
    fn reads_the_euro_on_either_side_of_the_sign() {
        for text in [
            "-12,50 €",
            "-12,50€",
            "€ -12,50",
            "-€12,50",
            "-12,50 EUR",
            "EUR -12,50",
            "12,50 € -",
            "12,50 eur-",
        ] {
            assert_eq!(de(text), Ok(-1250), "{text}");
        }
        assert_eq!(de("EUR 12"), Ok(1200));
    }

    #[test]
    fn refuses_two_signs() {
        for text in ["--12,50", "-12,50-", "+-12,50", "-+12,50", "+12,50-"] {
            assert_eq!(de(text), Err(AmountError::Format), "{text}");
        }
    }

    #[test]
    fn refuses_other_currencies() {
        for text in [
            "12,50 USD",
            "USD 12,50",
            "$12.50",
            "12,50 £",
            "-12,50 CHF",
            "12,50CHF",
            "¥1.200",
        ] {
            assert_eq!(de(text), Err(AmountError::NotEuro), "{text}");
        }
    }

    #[test]
    fn names_the_other_format_when_only_it_fits() {
        assert_eq!(de("12.50"), Err(AmountError::OtherFormat));
        assert_eq!(de("1,234.50"), Err(AmountError::OtherFormat));
        assert_eq!(de("-12.50 €"), Err(AmountError::OtherFormat));
        assert_eq!(en("12,50"), Err(AmountError::OtherFormat));
        assert_eq!(en("1.234,50"), Err(AmountError::OtherFormat));
    }

    #[test]
    fn no_cell_with_a_separator_reads_in_both_formats() {
        // Cents take one or two digits and thousands groups exactly three,
        // so a separator decides the format. Only plain digits read in
        // both, and then to the same amount.
        for text in [
            "1.500", "1,500", "1,5", "1.5", "12,505", "1.234,50", "1,234.50",
        ] {
            let both = (de(text), en(text));
            assert!(
                matches!(
                    both,
                    (Ok(_), Err(AmountError::OtherFormat)) | (Err(AmountError::OtherFormat), Ok(_))
                ),
                "{text}: {both:?}"
            );
        }
        assert_eq!(de("1500"), en("1500"));
    }

    #[test]
    fn refuses_formulas_and_text() {
        for text in [
            "=1+2",
            "=SUMME(A1:A3)",
            "+A1",
            "-A1",
            "@SUM(A1)",
            "abc",
            "12,50 Euro",
            "1 234,50",
            "-",
            "€",
            "EUR",
            "12,5,0",
            "12,50 chf",
        ] {
            assert_eq!(de(text), Err(AmountError::Format), "{text}");
        }
    }

    #[test]
    fn refuses_empty_cells() {
        assert_eq!(de(""), Err(AmountError::Empty));
        assert_eq!(de("  \t"), Err(AmountError::Empty));
    }

    #[test]
    fn reports_amounts_too_large_to_represent() {
        assert_eq!(de("99999999999999999999"), Err(AmountError::TooLarge));
        assert_eq!(en("-99999999999999999999"), Err(AmountError::TooLarge));
    }
    fn stored(decimal: &str) -> Result<(i64, bool), AmountError> {
        read_stored(decimal, None).map(|amount| (amount.value.cents(), amount.rounded))
    }

    #[test]
    fn reads_stored_numbers_exactly_whatever_the_format() {
        assert_eq!(stored("1234.5"), Ok((123_450, false)));
        assert_eq!(stored("-12.34"), Ok((-1234, false)));
        assert_eq!(stored("1500"), Ok((150_000, false)));
        assert_eq!(stored("0.1"), Ok((10, false)));
        assert_eq!(stored("7.50000"), Ok((750, false)));
    }

    #[test]
    fn rounds_stored_numbers_to_cents_half_away_from_zero() {
        assert_eq!(stored("2.3751"), Ok((238, true)));
        assert_eq!(stored("2.375"), Ok((238, true)));
        assert_eq!(stored("2.3749999"), Ok((237, true)));
        assert_eq!(stored("-2.375"), Ok((-238, true)));
        assert_eq!(stored("0.30000000000000004"), Ok((30, true)));
        assert_eq!(stored("0.995"), Ok((100, true)));
    }

    #[test]
    fn refuses_stored_numbers_in_other_currencies_or_out_of_shape() {
        assert_eq!(
            read_stored("12.5", Some("USD")).map(|a| a.value.cents()),
            Err(AmountError::NotEuro)
        );
        assert_eq!(
            read_stored("12.5", Some("EUR")).map(|a| a.value.cents()),
            Ok(1250)
        );
        for decimal in ["", "-", ".5", "1e5", "1,5", "--1", "1.2.3", " 1"] {
            assert_eq!(stored(decimal), Err(AmountError::Format), "{decimal}");
        }
        assert_eq!(stored("99999999999999999999"), Err(AmountError::TooLarge));
    }

    #[test]
    fn writes_stored_numbers_with_every_decimal_place() {
        assert_eq!(format_stored("2.3751"), "2,3751\u{a0}€");
        assert_eq!(format_stored("-1234567.125"), "−1.234.567,125\u{a0}€");
        assert_eq!(format_stored("100"), "100\u{a0}€");
    }
}

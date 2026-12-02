//! Reading and writing amounts the way German users type and read them.
//!
//! This is presentation only: what is parsed here becomes the canonical
//! [`Eur`], and nothing downstream knows which locale it came from.
//! Input that could mean two different amounts is refused with an example
//! instead of being guessed at.

use crate::domain::money::Eur;

/// Why a text is not an amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AmountError {
    /// Nothing entered.
    Empty,
    /// A full stop followed by one or two digits, as in `12.50`: English
    /// notation, or a typo for `12,50`. Either way it is not read.
    DotAsDecimal,
    /// Anything else that isn't written like `1.234,50`.
    Format,
    /// Too many digits to represent.
    TooLarge,
}

/// Reads a non-negative amount written the German way: `1234`, `1234,5`,
/// `1234,50` or `1.234,50`, optionally followed or preceded by `€`.
///
/// Full stops may only group thousands, so `1.234` is 1234 euros. A full
/// stop before the last one or two digits, as in `12.50`, is refused,
/// because it reads as a decimal point to many people. Signs, spaces
/// inside the number and more than two decimals are refused as well.
pub fn parse_amount(text: &str) -> Result<Eur, AmountError> {
    let text = text.trim();
    let text = text.strip_suffix('€').unwrap_or(text).trim_end();
    let text = text.strip_prefix('€').unwrap_or(text).trim_start();
    if text.is_empty() {
        return Err(AmountError::Empty);
    }
    let (euros, cents) = match text.split_once(',') {
        Some((euros, cents)) => (euros, Some(cents)),
        None => (euros_only_dot_as_decimal(text)?, None),
    };
    let euros = parse_euros(euros)?;
    let cents = match cents {
        None => 0,
        Some(cents) => parse_cents(cents)?,
    };
    euros
        .checked_mul(100)
        .and_then(|euros| euros.checked_add(cents))
        .map(Eur::from_cents)
        .ok_or(AmountError::TooLarge)
}

/// Without a comma, a final group of one or two digits after a full stop
/// means someone wrote a decimal point.
fn euros_only_dot_as_decimal(text: &str) -> Result<&str, AmountError> {
    match text.rsplit_once('.') {
        Some((before, after))
            if (1..=2).contains(&after.len())
                && all_digits(after)
                && !before.is_empty()
                && all_digits(before) =>
        {
            Err(AmountError::DotAsDecimal)
        }
        _ => Ok(text),
    }
}

/// Whole euros: digits, optionally grouped in thousands by full stops.
fn parse_euros(text: &str) -> Result<i64, AmountError> {
    let mut groups = text.split('.');
    let first = groups.next().unwrap_or_default();
    let mut digits = String::with_capacity(text.len());
    if !all_digits(first) || first.is_empty() {
        return Err(AmountError::Format);
    }
    digits.push_str(first);
    let mut grouped = false;
    for group in groups {
        if group.len() != 3 || !all_digits(group) {
            return Err(AmountError::Format);
        }
        grouped = true;
        digits.push_str(group);
    }
    if grouped && !(1..=3).contains(&first.len()) {
        return Err(AmountError::Format);
    }
    digits.parse().map_err(|_| AmountError::TooLarge)
}

/// One or two digits of cents; `5` is 50 cents.
fn parse_cents(text: &str) -> Result<i64, AmountError> {
    if !all_digits(text) {
        return Err(AmountError::Format);
    }
    match text.len() {
        1 => Ok(i64::from(text.as_bytes()[0] - b'0') * 10),
        2 => text.parse().map_err(|_| AmountError::Format),
        _ => Err(AmountError::Format),
    }
}

/// ASCII digits only; other Unicode digits are refused.
fn all_digits(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_digit())
}

/// Writes an amount for display, such as `1.234,50 €`: thousands grouped
/// by full stops, a comma before the cents, a no-break space before the
/// euro sign and a minus sign for negative amounts.
pub fn format_amount(amount: Eur) -> String {
    let sign = if amount.is_negative() { "−" } else { "" };
    let cents = amount.cents().unsigned_abs();
    format!(
        "{sign}{},{:02}\u{a0}€",
        group_thousands(cents / 100),
        cents % 100
    )
}

/// Writes an amount without grouping or currency, such as `1234,50`.
/// Forms use it to show a stored amount for editing, and [`parse_amount`]
/// reads it back unless it is negative.
pub fn amount_for_input(amount: Eur) -> String {
    let cents = amount.cents().unsigned_abs();
    let sign = if amount.is_negative() { "-" } else { "" };
    format!("{sign}{},{:02}", cents / 100, cents % 100)
}

fn group_thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cents(text: &str) -> Result<i64, AmountError> {
        parse_amount(text).map(Eur::cents)
    }

    #[test]
    fn reads_german_amounts() {
        assert_eq!(cents("125,50"), Ok(12_550));
        assert_eq!(cents("125,5"), Ok(12_550));
        assert_eq!(cents("125,05"), Ok(12_505));
        assert_eq!(cents("125"), Ok(12_500));
        assert_eq!(cents("0,01"), Ok(1));
        assert_eq!(cents("0"), Ok(0));
        assert_eq!(cents("1.234,50"), Ok(123_450));
        assert_eq!(cents("1.234.567,89"), Ok(123_456_789));
        assert_eq!(cents("30000"), Ok(3_000_000));
    }

    #[test]
    fn reads_a_full_stop_before_three_digits_as_thousands() {
        assert_eq!(cents("1.234"), Ok(123_400));
        assert_eq!(cents("30.000"), Ok(3_000_000));
        assert_eq!(cents("1.000.000"), Ok(100_000_000));
    }

    #[test]
    fn accepts_the_euro_sign_and_surrounding_space() {
        assert_eq!(cents(" 125,50 € "), Ok(12_550));
        assert_eq!(cents("125,50€"), Ok(12_550));
        assert_eq!(cents("€ 125,50"), Ok(12_550));
        assert_eq!(cents("1.234,50\u{a0}€"), Ok(123_450));
    }

    #[test]
    fn refuses_a_full_stop_as_decimal_point() {
        for text in ["12.50", "12.5", "0.99", "1234.56"] {
            assert_eq!(cents(text), Err(AmountError::DotAsDecimal), "{text:?}");
        }
    }

    #[test]
    fn refuses_empty_input() {
        for text in ["", "  ", "€", " € "] {
            assert_eq!(cents(text), Err(AmountError::Empty), "{text:?}");
        }
    }

    #[test]
    fn refuses_what_it_would_have_to_guess() {
        for text in [
            "1.23,50",
            "12.3456",
            "1.2345",
            "1234.567",
            ".5",
            ",50",
            "12,",
            "12,345",
            "1,234,50",
            "1.234.5",
            "1 234,50",
            "-12,50",
            "+12,50",
            "12,50-",
            "zwölf",
            "12e3",
            "１２",
            "12.",
            "1..234",
            "1234.567,00",
            "€€12",
            "EUR 12",
        ] {
            assert_eq!(cents(text), Err(AmountError::Format), "{text:?}");
        }
    }

    #[test]
    fn reports_amounts_too_large_to_represent() {
        assert_eq!(cents("92233720368547758"), Ok(9_223_372_036_854_775_800));
        assert_eq!(cents("92233720368547759"), Err(AmountError::TooLarge));
        assert_eq!(cents("99999999999999999999999"), Err(AmountError::TooLarge));
    }

    #[test]
    fn formats_for_display() {
        let format = |cents| format_amount(Eur::from_cents(cents));
        assert_eq!(format(0), "0,00\u{a0}€");
        assert_eq!(format(5), "0,05\u{a0}€");
        assert_eq!(format(12_550), "125,50\u{a0}€");
        assert_eq!(format(123_450), "1.234,50\u{a0}€");
        assert_eq!(format(3_000_000), "30.000,00\u{a0}€");
        assert_eq!(format(123_456_789), "1.234.567,89\u{a0}€");
        assert_eq!(format(-123_450), "−1.234,50\u{a0}€");
        assert_eq!(format(i64::MIN), "−92.233.720.368.547.758,08\u{a0}€");
    }

    #[test]
    fn input_form_reads_back_to_the_same_amount() {
        for amount in [0, 1, 50, 12_550, 123_450, 99_999_999_999] {
            let amount = Eur::from_cents(amount);
            assert_eq!(parse_amount(&amount_for_input(amount)), Ok(amount));
        }
        assert_eq!(amount_for_input(Eur::from_cents(123_450)), "1234,50");
    }

    #[test]
    fn display_form_reads_back_to_the_same_amount() {
        for amount in [0, 1, 50, 12_550, 123_450, 99_999_999_999] {
            let amount = Eur::from_cents(amount);
            assert_eq!(parse_amount(&format_amount(amount)), Ok(amount));
        }
    }
}

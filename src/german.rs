//! Reading and writing amounts and dates the way German users type and
//! read them.
//!
//! Forms and table imports both read input through here. What is parsed
//! becomes the canonical [`Eur`] or [`Date`], and nothing downstream knows
//! which locale it came from. Input that could mean two different values is refused with an
//! example instead of being guessed at.

use jiff::civil::Date;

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

/// Reads an amount as people type it into a form, a little more leniently
/// than [`parse_amount`] but never ambiguously:
///
/// - a full stop before the last one or two digits is a decimal point
///   when it is the only separator, as in `15.50` (thousands groups always
///   have three digits, so this can't be one);
/// - spaces may group thousands, as in `1 200,50`, also no-break and
///   narrow no-break spaces as programs copy them;
/// - `15,-` and `15,--` are whole euros, as invoices write them.
///
/// Imports keep the stricter [`parse_amount`], where a column in the other
/// number format must be recognised rather than read.
pub fn parse_typed_amount(text: &str) -> Result<Eur, AmountError> {
    let text = text.trim();
    let text = text.strip_suffix('€').unwrap_or(text).trim_end();
    let text = text.strip_prefix('€').unwrap_or(text).trim_start();
    let text = text
        .strip_suffix(",--")
        .or_else(|| text.strip_suffix(",-"))
        .unwrap_or(text);
    let is_space = |c: char| matches!(c, ' ' | '\u{a0}' | '\u{202f}');
    if text.contains(is_space) {
        // Spaces only ever group thousands.
        let grouped: String = text
            .chars()
            .map(|c| if is_space(c) { '.' } else { c })
            .collect();
        return match parse_amount(&grouped) {
            Err(AmountError::DotAsDecimal) => Err(AmountError::Format),
            result => result,
        };
    }
    if !text.contains(',')
        && let Some((euros, cents)) = text.split_once('.')
        && !euros.is_empty()
        && all_digits(euros)
        && (1..=2).contains(&cents.len())
        && all_digits(cents)
    {
        return parse_amount(&format!("{euros},{cents}"));
    }
    parse_amount(text)
}

/// Reads a typed amount with an optional leading `+` or `-`, such as
/// `-49,90` or `+1.200`, by the rules of [`parse_typed_amount`]. Without
/// a sign the amount is positive.
pub fn parse_signed_typed_amount(text: &str) -> Result<Eur, AmountError> {
    let text = text.trim();
    let (negative, number) = match (text.strip_prefix('-'), text.strip_prefix('+')) {
        (Some(rest), _) => (true, rest),
        (_, Some(rest)) => (false, rest),
        _ => (false, text),
    };
    if number.trim_start().starts_with(['-', '+']) {
        return Err(AmountError::Format);
    }
    let amount = parse_typed_amount(number)?;
    if negative {
        amount.checked_neg().map_err(|_| AmountError::TooLarge)
    } else {
        Ok(amount)
    }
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

/// Writes an amount for a form field, without the currency, such as
/// `1.234,50`. Forms use it to show a stored or typed amount in its usual
/// form, and [`parse_amount`] reads it back unless it is negative.
pub fn amount_for_input(amount: Eur) -> String {
    let cents = amount.cents().unsigned_abs();
    let sign = if amount.is_negative() { "-" } else { "" };
    format!("{sign}{},{:02}", group_thousands(cents / 100), cents % 100)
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

/// Why a text is not a date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateError {
    /// Nothing entered.
    Empty,
    /// Not written like `15.03.2026`.
    Format,
    /// Written correctly, but no such day exists, such as `31.04.2026`.
    NoSuchDay,
}

/// Reads a date written as `TT.MM.JJJJ`, such as `15.03.2026` or
/// `1.3.2026`. The year needs all four digits: `1.3.26` could be 1926 or
/// 2026. The ISO form `2026-03-15` is accepted too, as some browsers and
/// tools fill it in.
pub fn parse_date(text: &str) -> Result<Date, DateError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(DateError::Empty);
    }
    let (day, month, year) = if let Some([day, month, year]) = split3(text, '.') {
        if !(1..=2).contains(&day.len()) || !(1..=2).contains(&month.len()) {
            return Err(DateError::Format);
        }
        (day, month, year)
    } else if let Some([year, month, day]) = split3(text, '-') {
        if day.len() != 2 || month.len() != 2 {
            return Err(DateError::Format);
        }
        (day, month, year)
    } else {
        return Err(DateError::Format);
    };
    if year.len() != 4 || ![day, month, year].iter().all(|part| all_digits(part)) {
        return Err(DateError::Format);
    }
    // At most four ASCII digits each, so these cannot fail.
    let year: i16 = year.parse().map_err(|_| DateError::Format)?;
    let month: i8 = month.parse().map_err(|_| DateError::Format)?;
    let day: i8 = day.parse().map_err(|_| DateError::Format)?;
    Date::new(year, month, day).map_err(|_| DateError::NoSuchDay)
}

/// Completes a date typed short in a form whose dates belong to `year`,
/// so the result reads with [`parse_date`]: without a year, `15.1.` or
/// `15.01.`, it takes `year`; with a two-digit year, `15.1.26`, the
/// century of `year`. Any other text, including a full date, gives `None`
/// and is left as it is.
///
/// A two-digit year alone is ambiguous (1926 or 2026), so this is only for
/// fields that accept dates of `year` alone: there a completed date in
/// another year is still refused as such. A day and a month have one or
/// two digits; without a year the closing dot is needed, as `15.1` could
/// be the start of a full date. Whether the day exists is left to
/// [`parse_date`].
pub fn complete_short_date(text: &str, year: i16) -> Option<String> {
    let [day, month, rest] = split3(text.trim(), '.')?;
    let short = |part: &str| (1..=2).contains(&part.len()) && all_digits(part);
    if !short(day) || !short(month) {
        return None;
    }
    match rest.len() {
        0 => Some(format!("{day:0>2}.{month:0>2}.{year:04}")),
        2 if all_digits(rest) => Some(format!("{day:0>2}.{month:0>2}.{:02}{rest}", year / 100)),
        _ => None,
    }
}

/// Splits text into exactly three parts.
fn split3(text: &str, separator: char) -> Option<[&str; 3]> {
    let mut parts = text.split(separator);
    let found = [parts.next()?, parts.next()?, parts.next()?];
    parts.next().is_none().then_some(found)
}

/// Writes a date for display and for editing, such as `05.03.2026`.
pub fn format_date(date: Date) -> String {
    format!("{:02}.{:02}.{:04}", date.day(), date.month(), date.year())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i16, month: i8, day: i8) -> Date {
        Date::new(year, month, day).unwrap()
    }

    #[test]
    fn reads_german_dates() {
        assert_eq!(parse_date("15.03.2026"), Ok(date(2026, 3, 15)));
        assert_eq!(parse_date("05.03.2026"), Ok(date(2026, 3, 5)));
        assert_eq!(parse_date("5.3.2026"), Ok(date(2026, 3, 5)));
        assert_eq!(parse_date(" 31.12.2026 "), Ok(date(2026, 12, 31)));
        assert_eq!(parse_date("01.01.2026"), Ok(date(2026, 1, 1)));
    }

    #[test]
    fn completes_dates_typed_short() {
        assert_eq!(
            complete_short_date("15.1.", 2026).as_deref(),
            Some("15.01.2026")
        );
        assert_eq!(
            complete_short_date(" 5.03. ", 2026).as_deref(),
            Some("05.03.2026")
        );
        assert_eq!(
            complete_short_date("31.2.", 2026).as_deref(),
            Some("31.02.2026")
        );
        assert_eq!(parse_date("31.02.2026"), Err(DateError::NoSuchDay));
        assert_eq!(
            complete_short_date("1.1.26", 2026).as_deref(),
            Some("01.01.2026")
        );
        // Another year completes too; the form refuses it as such.
        assert_eq!(
            complete_short_date("31.12.25", 2026).as_deref(),
            Some("31.12.2025")
        );
        for text in [
            "15.01.2026",
            "15.1.2",
            "15.1.260",
            "15.1.2x",
            "15.1",
            "15..",
            ".1.",
            "123.1.",
            "1a.1.",
            "15.1.x",
            "2026-01-15",
            "",
        ] {
            assert_eq!(complete_short_date(text, 2026), None, "{text:?}");
        }
    }

    #[test]
    fn reads_iso_dates() {
        assert_eq!(parse_date("2026-03-15"), Ok(date(2026, 3, 15)));
        assert_eq!(parse_date("2026-3-15"), Err(DateError::Format));
    }

    #[test]
    fn refuses_days_that_do_not_exist() {
        for text in [
            "31.04.2026",
            "29.02.2026",
            "30.02.2028",
            "00.01.2026",
            "01.13.2026",
            "01.00.2026",
        ] {
            assert_eq!(parse_date(text), Err(DateError::NoSuchDay), "{text:?}");
        }
        assert_eq!(parse_date("29.02.2028"), Ok(date(2028, 2, 29)));
        assert_eq!(parse_date("29.02.2000"), Ok(date(2000, 2, 29)));
        assert_eq!(parse_date("29.02.2100"), Err(DateError::NoSuchDay));
    }

    #[test]
    fn refuses_dates_it_would_have_to_guess() {
        for text in [
            "15.03.26",
            "15.3.",
            "15.03",
            "15032026",
            "15/03/2026",
            "03/15/2026",
            "15.03.2026.",
            "15..2026",
            "015.03.2026",
            "15.03.02026",
            "+5.03.2026",
            "15. 03. 2026",
            "１５.03.2026",
            "15.03.2026 12:00",
            "2026-03-15T00:00",
            "heute",
        ] {
            assert_eq!(parse_date(text), Err(DateError::Format), "{text:?}");
        }
        assert_eq!(parse_date(""), Err(DateError::Empty));
        assert_eq!(parse_date("  "), Err(DateError::Empty));
    }

    #[test]
    fn formats_dates_with_leading_zeros() {
        assert_eq!(format_date(date(2026, 3, 5)), "05.03.2026");
        assert_eq!(format_date(date(2026, 12, 31)), "31.12.2026");
    }

    #[test]
    fn formatted_dates_read_back_to_the_same_day() {
        for day in [
            date(2026, 1, 1),
            date(2026, 2, 28),
            date(2028, 2, 29),
            date(2026, 12, 31),
        ] {
            assert_eq!(parse_date(&format_date(day)), Ok(day));
        }
    }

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

    fn typed(text: &str) -> Result<i64, AmountError> {
        parse_typed_amount(text).map(Eur::cents)
    }

    #[test]
    fn typed_amounts_take_a_lone_full_stop_as_decimal_point() {
        assert_eq!(typed("15"), Ok(1_500));
        assert_eq!(typed("15.5"), Ok(1_550));
        assert_eq!(typed("15.50"), Ok(1_550));
        assert_eq!(typed("0.99 €"), Ok(99));
        assert_eq!(typed("1.500"), Ok(150_000), "three digits group thousands");
        assert_eq!(typed("15.505"), Ok(1_550_500));
        assert_eq!(typed("1.234,50"), Ok(123_450));
        for text in ["1.234.50", "1.234.5", ".50", "15.", "15.5.0"] {
            assert!(typed(text).is_err(), "{text:?}");
        }
        // Imports keep refusing it.
        assert_eq!(cents("15.50"), Err(AmountError::DotAsDecimal));
    }

    #[test]
    fn typed_amounts_may_group_thousands_with_spaces() {
        assert_eq!(typed("1 200"), Ok(120_000));
        assert_eq!(typed("1 200,50"), Ok(120_050));
        assert_eq!(typed("1\u{a0}234\u{202f}567,89 €"), Ok(123_456_789));
        for text in ["12 50", "1 20", "1  200", "1 200.50", "12 345 6"] {
            assert_eq!(typed(text), Err(AmountError::Format), "{text:?}");
        }
    }

    #[test]
    fn typed_amounts_read_a_dash_as_whole_euros() {
        assert_eq!(typed("15,-"), Ok(1_500));
        assert_eq!(typed("1.500,--"), Ok(150_000));
        assert_eq!(typed("15,- €"), Ok(1_500));
        assert!(typed("15,---").is_err());
        assert!(typed(",-").is_err());
    }

    #[test]
    fn signed_typed_amounts_keep_their_sign() {
        let signed = |text| parse_signed_typed_amount(text).map(Eur::cents);
        assert_eq!(signed("-49,90"), Ok(-4_990));
        assert_eq!(signed("- 49.9"), Ok(-4_990));
        assert_eq!(signed("+1.200"), Ok(120_000));
        assert_eq!(signed("1 200,-"), Ok(120_000));
        assert_eq!(signed("-0"), Ok(0));
        for text in ["--5", "+-5", "-", "5-", "\u{2212}5", "-€"] {
            assert!(signed(text).is_err(), "{text:?}");
        }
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
        assert_eq!(amount_for_input(Eur::from_cents(123_450)), "1.234,50");
        assert_eq!(
            amount_for_input(Eur::from_cents(99_999_999_999)),
            "999.999.999,99"
        );
    }

    #[test]
    fn display_form_reads_back_to_the_same_amount() {
        for amount in [0, 1, 50, 12_550, 123_450, 99_999_999_999] {
            let amount = Eur::from_cents(amount);
            assert_eq!(parse_amount(&format_amount(amount)), Ok(amount));
        }
    }
}

//! Money.
//!
//! Amounts are whole cents in an integer, so adding and subtracting them is
//! exact. There is no floating point anywhere near money, and no operator
//! overloading: every operation is checked and reports overflow instead of
//! wrapping or panicking. A rule that needs fractions of a cent, such as a
//! rate applied to an amount, works with exact decimals and rounds back to
//! cents explicitly, by the rounding that rule prescribes.

use std::fmt;

/// An amount in euros, exact to the cent. It can be negative.
///
/// The currency is part of the type. Amounts in other currencies are out of
/// scope and cannot be mixed in by accident.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Eur {
    cents: i64,
}

/// An amount would leave the representable range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoneyOverflow;

impl Eur {
    pub const ZERO: Self = Self { cents: 0 };

    pub const fn from_cents(cents: i64) -> Self {
        Self { cents }
    }

    pub const fn cents(self) -> i64 {
        self.cents
    }

    pub const fn is_zero(self) -> bool {
        self.cents == 0
    }

    pub const fn is_negative(self) -> bool {
        self.cents < 0
    }

    pub fn checked_add(self, other: Self) -> Result<Self, MoneyOverflow> {
        self.cents
            .checked_add(other.cents)
            .map(Self::from_cents)
            .ok_or(MoneyOverflow)
    }

    pub fn checked_sub(self, other: Self) -> Result<Self, MoneyOverflow> {
        self.cents
            .checked_sub(other.cents)
            .map(Self::from_cents)
            .ok_or(MoneyOverflow)
    }

    pub fn checked_neg(self) -> Result<Self, MoneyOverflow> {
        self.cents
            .checked_neg()
            .map(Self::from_cents)
            .ok_or(MoneyOverflow)
    }

    /// Adds up amounts, failing on overflow. Nothing to add is zero.
    pub fn checked_sum(amounts: impl IntoIterator<Item = Self>) -> Result<Self, MoneyOverflow> {
        amounts
            .into_iter()
            .try_fold(Self::ZERO, |total, amount| total.checked_add(amount))
    }
}

/// The canonical, locale-independent form, such as `-1234.05`: an optional
/// minus sign, the euros without grouping, a full stop and two digits of
/// cents. User interfaces format amounts for their locale instead.
impl fmt::Display for Eur {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.is_negative() { "-" } else { "" };
        let cents = self.cents.unsigned_abs();
        write!(f, "{sign}{}.{:02}", cents / 100, cents % 100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eur(cents: i64) -> Eur {
        Eur::from_cents(cents)
    }

    #[test]
    fn adds_cents_exactly() {
        // 0.1 + 0.2 is not 0.3 in binary floating point; in cents it is.
        assert_eq!(eur(10).checked_add(eur(20)), Ok(eur(30)));
        let thousand_cents = std::iter::repeat_n(eur(1), 1000);
        assert_eq!(Eur::checked_sum(thousand_cents), Ok(eur(1000)));
    }

    #[test]
    fn keeps_signs() {
        assert_eq!(eur(500).checked_sub(eur(750)), Ok(eur(-250)));
        assert!(eur(-1).is_negative());
        assert!(!eur(0).is_negative());
        assert!(!eur(1).is_negative());
        assert_eq!(eur(250).checked_neg(), Ok(eur(-250)));
        assert_eq!(eur(-250).checked_neg(), Ok(eur(250)));
        assert_eq!(eur(0).checked_neg(), Ok(eur(0)));
    }

    #[test]
    fn zero_is_a_real_amount() {
        assert!(Eur::ZERO.is_zero());
        assert_eq!(Eur::default(), Eur::ZERO);
        assert!(!eur(1).is_zero());
        assert!(!eur(-1).is_zero());
    }

    #[test]
    fn sums_nothing_to_zero() {
        assert_eq!(Eur::checked_sum([]), Ok(Eur::ZERO));
    }

    #[test]
    fn reports_overflow_instead_of_wrapping() {
        let max = eur(i64::MAX);
        let min = eur(i64::MIN);
        assert_eq!(max.checked_add(eur(1)), Err(MoneyOverflow));
        assert_eq!(min.checked_sub(eur(1)), Err(MoneyOverflow));
        assert_eq!(min.checked_neg(), Err(MoneyOverflow));
        assert_eq!(Eur::checked_sum([max, eur(1), eur(-1)]), Err(MoneyOverflow));
    }

    #[test]
    fn displays_canonical_form() {
        assert_eq!(eur(0).to_string(), "0.00");
        assert_eq!(eur(5).to_string(), "0.05");
        assert_eq!(eur(-5).to_string(), "-0.05");
        assert_eq!(eur(30).to_string(), "0.30");
        assert_eq!(eur(123_405).to_string(), "1234.05");
        assert_eq!(eur(-2_400_000).to_string(), "-24000.00");
        assert_eq!(eur(i64::MIN).to_string(), "-92233720368547758.08");
        assert_eq!(eur(i64::MAX).to_string(), "92233720368547758.07");
    }
}

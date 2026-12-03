//! Manually recorded receipts and expenses.
//!
//! An entry is one payment: money received for the business (a receipt,
//! Betriebseinnahme) or paid for it (an expense, Betriebsausgabe), on the
//! day it was paid. What it means for the profit is for the EÜR rules to
//! decide; an entry only records what happened.

use jiff::civil::Date;

use super::money::{Eur, MoneyOverflow};
use super::period::TaxYear;

/// Whether money came in or went out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntryKind {
    Receipt,
    Expense,
}

/// What a payment was for, such as "Rechnung 2026-014, Website Müller".
///
/// It is trimmed, not empty and at most [`Description::MAX_CHARS`]
/// characters long. The database checks the same rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Description(String);

/// Why a text is not a valid description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DescriptionError {
    /// Nothing but whitespace.
    Empty,
    /// More than [`Description::MAX_CHARS`] characters after trimming.
    TooLong,
}

impl Description {
    /// The most characters (Unicode scalar values) a description may have.
    pub const MAX_CHARS: usize = 300;

    /// Validates a description, removing surrounding whitespace.
    pub fn parse(text: &str) -> Result<Self, DescriptionError> {
        let text = text.trim();
        if text.is_empty() {
            Err(DescriptionError::Empty)
        } else if text.chars().count() > Self::MAX_CHARS {
            Err(DescriptionError::TooLong)
        } else {
            Ok(Self(text.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The number or other identifier of the document behind a payment, as
/// written on it, such as an invoice number "RE-2026-014". Optional: it
/// helps to find the document, the tax rules don't depend on it. Several
/// payments may name the same document, for example when an invoice is
/// paid in parts.
///
/// It is trimmed, not empty, at most [`Reference::MAX_CHARS`] characters
/// long and free of control characters. The database checks the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference(String);

/// Why a text is not a valid document reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceError {
    /// More than [`Reference::MAX_CHARS`] characters after trimming.
    TooLong,
    /// A control character, such as a tab or line break.
    Control,
}

impl Reference {
    /// The most characters (Unicode scalar values) a reference may have.
    pub const MAX_CHARS: usize = 50;

    /// Validates an optional reference, removing surrounding whitespace.
    /// Nothing but whitespace means there is none.
    pub fn parse_optional(text: &str) -> Result<Option<Self>, ReferenceError> {
        let text = text.trim();
        if text.is_empty() {
            Ok(None)
        } else if text.chars().count() > Self::MAX_CHARS {
            Err(ReferenceError::TooLong)
        } else if text.chars().any(char::is_control) {
            Err(ReferenceError::Control)
        } else {
            Ok(Some(Self(text.to_owned())))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The amount of one payment: more than zero and at most
/// [`PaymentAmount::MAX`]. Whether it adds or subtracts follows from the
/// [`EntryKind`], never from a sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaymentAmount(Eur);

/// Why an amount can't be the amount of a payment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaymentAmountError {
    /// Zero or less. A payment of nothing is no payment, and a refund is
    /// not part of the supported scope yet.
    NotPositive,
    /// More than [`PaymentAmount::MAX`].
    TooLarge,
}

impl PaymentAmount {
    /// 999.999.999,99 €: far beyond the supported scope, and small enough
    /// that sums over any realistic number of entries stay exact.
    pub const MAX: Eur = Eur::from_cents(99_999_999_999);

    pub fn new(amount: Eur) -> Result<Self, PaymentAmountError> {
        if amount <= Eur::ZERO {
            Err(PaymentAmountError::NotPositive)
        } else if amount > Self::MAX {
            Err(PaymentAmountError::TooLarge)
        } else {
            Ok(Self(amount))
        }
    }

    pub fn get(self) -> Eur {
        self.0
    }
}

/// One payment as recorded.
///
/// It names what it was for with a description, the document behind it,
/// or both, so it can be traced (see [`Entry::is_traceable`]). The
/// database refuses an entry with neither.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The document behind the payment, if one is named.
    pub reference: Option<Reference>,
    pub kind: EntryKind,
    /// The day the money was received or paid.
    pub paid_on: Date,
    pub amount: PaymentAmount,
    /// What the payment was for, if described.
    pub description: Option<Description>,
}

impl Entry {
    /// Whether the entry says what it was for, by a description or by the
    /// document it names, which tells it. The calculation needs neither,
    /// but a payment that can't be traced can't be explained when asked.
    pub fn is_traceable(&self) -> bool {
        self.description.is_some() || self.reference.is_some()
    }

    /// Whether the payment was made in the calendar year `year`.
    ///
    /// Payments of the supported scope count in the year they were paid
    /// (§ 11 EStG). Its exceptions around the turn of the year are excluded
    /// by the eligibility interview, so an entry paid in another year
    /// belongs to another case.
    pub fn paid_in(&self, year: TaxYear) -> bool {
        i32::from(self.paid_on.year()) == i32::from(year.get())
    }
}

/// The sums of receipts and of expenses over a set of entries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub receipts: Eur,
    pub expenses: Eur,
}

impl Totals {
    /// Adds up each of the given entries once. Which entries count, such
    /// as only the latest version of a corrected one, is the caller's
    /// choice.
    pub fn of<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> Result<Self, MoneyOverflow> {
        entries
            .into_iter()
            .try_fold(Self::default(), |totals, entry| {
                let amount = entry.amount.get();
                Ok(match entry.kind {
                    EntryKind::Receipt => Self {
                        receipts: totals.receipts.checked_add(amount)?,
                        ..totals
                    },
                    EntryKind::Expense => Self {
                        expenses: totals.expenses.checked_add(amount)?,
                        ..totals
                    },
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_optional_trimmed_and_bounded() {
        assert_eq!(Reference::parse_optional("  "), Ok(None));
        let reference = Reference::parse_optional(" RE-2026-014 ").unwrap().unwrap();
        assert_eq!(reference.as_str(), "RE-2026-014");
        let longest = "ä".repeat(Reference::MAX_CHARS);
        assert!(Reference::parse_optional(&longest).unwrap().is_some());
        assert_eq!(
            Reference::parse_optional(&format!("{longest}x")),
            Err(ReferenceError::TooLong)
        );
        assert_eq!(
            Reference::parse_optional("RE\t14"),
            Err(ReferenceError::Control)
        );
    }

    fn entry(kind: EntryKind, paid_on: Date, cents: i64) -> Entry {
        Entry {
            reference: None,
            kind,
            paid_on,
            amount: PaymentAmount::new(Eur::from_cents(cents)).unwrap(),
            description: Some(Description::parse("Beispiel").unwrap()),
        }
    }

    fn year(year: i32) -> TaxYear {
        TaxYear::new(year).unwrap()
    }

    #[test]
    fn description_is_trimmed_and_limited() {
        assert_eq!(
            Description::parse("  Rechnung 14\n").unwrap().as_str(),
            "Rechnung 14"
        );
        assert_eq!(Description::parse(" \t"), Err(DescriptionError::Empty));
        let longest = "ä".repeat(Description::MAX_CHARS);
        assert!(Description::parse(&longest).is_ok());
        let too_long = "ä".repeat(Description::MAX_CHARS + 1);
        assert_eq!(
            Description::parse(&too_long),
            Err(DescriptionError::TooLong)
        );
    }

    #[test]
    fn payment_amount_is_positive_and_bounded() {
        let new = |cents| PaymentAmount::new(Eur::from_cents(cents));
        assert_eq!(new(1).map(PaymentAmount::get), Ok(Eur::from_cents(1)));
        assert_eq!(
            new(99_999_999_999).map(PaymentAmount::get),
            Ok(PaymentAmount::MAX)
        );
        assert_eq!(new(0), Err(PaymentAmountError::NotPositive));
        assert_eq!(new(-1), Err(PaymentAmountError::NotPositive));
        assert_eq!(new(100_000_000_000), Err(PaymentAmountError::TooLarge));
    }

    #[test]
    fn belongs_to_the_year_it_was_paid_in() {
        let first = entry(EntryKind::Receipt, Date::constant(2026, 1, 1), 100);
        let last = entry(EntryKind::Expense, Date::constant(2026, 12, 31), 100);
        let next = entry(EntryKind::Receipt, Date::constant(2027, 1, 1), 100);
        let before = entry(EntryKind::Receipt, Date::constant(2025, 12, 31), 100);
        assert!(first.paid_in(year(2026)));
        assert!(last.paid_in(year(2026)));
        assert!(!next.paid_in(year(2026)));
        assert!(!before.paid_in(year(2026)));
        assert!(next.paid_in(year(2027)));
    }

    #[test]
    fn totals_keep_receipts_and_expenses_apart() {
        let day = Date::constant(2026, 3, 15);
        let entries = [
            entry(EntryKind::Receipt, day, 3_000_000),
            entry(EntryKind::Expense, day, 450_000),
            entry(EntryKind::Expense, day, 150_000),
        ];
        assert_eq!(
            Totals::of(&entries),
            Ok(Totals {
                receipts: Eur::from_cents(3_000_000),
                expenses: Eur::from_cents(600_000),
            })
        );
    }

    #[test]
    fn totals_of_nothing_are_zero() {
        assert_eq!(Totals::of([]), Ok(Totals::default()));
    }
}

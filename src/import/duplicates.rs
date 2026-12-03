//! Whether imported payments are already recorded.
//!
//! An import must never count a payment twice, but it can't know for
//! sure: a bank statement may hold two identical payments on one day. So
//! every row gets a state, and the caller leaves duplicates out unless the
//! user includes them deliberately.
//!
//! - *Exact*: an existing entry has the same payment date, amount, kind
//!   and description, the description compared after
//!   [`normalise_description`].
//! - *Likely*: an existing entry has the same payment date and amount;
//!   kind and description may differ, because both are often written
//!   differently by hand than in a bank export.
//! - *Repeat*: an earlier row of the same import is an exact duplicate.
//!   Rows that only share date and amount are not flagged, because rows
//!   of one source are separate records by construction.
//!
//! The first of these that applies wins, in this order.

use std::collections::HashMap;

use jiff::civil::Date;

use crate::domain::entry::{Entry, EntryKind};
use crate::domain::money::Eur;

/// The duplicate state of one imported row. `K` identifies an existing
/// entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Duplicate<K> {
    New,
    /// Same date, amount, kind and description as this existing entry.
    Exact(K),
    /// Same date and amount as this existing entry.
    Likely(K),
    /// Same as the imported row at this index, which comes earlier.
    Repeat(usize),
}

impl<K> Duplicate<K> {
    pub fn is_new(&self) -> bool {
        matches!(self, Self::New)
    }
}

/// Lowercased, with every run of whitespace turned into one space and
/// none at the ends, so "Miete  März" and "miete März" compare equal.
pub fn normalise_description(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The state of each of `rows`, in order. `existing` are the entries
/// that count, each with its id; the first match in their order is named.
pub fn classify<'a, K: Copy>(
    rows: &[&Entry],
    existing: impl IntoIterator<Item = (K, &'a Entry)>,
) -> Vec<Duplicate<K>> {
    let mut by_day_and_amount: HashMap<(Date, Eur), Vec<(K, &Entry)>> = HashMap::new();
    for (id, entry) in existing {
        by_day_and_amount
            .entry(key(entry))
            .or_default()
            .push((id, entry));
    }
    let mut seen: HashMap<Exact, usize> = HashMap::new();
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            let exact = Exact::of(row);
            let candidates = by_day_and_amount.get(&key(row));
            if let Some(&(id, _)) = candidates
                .into_iter()
                .flatten()
                .find(|(_, entry)| Exact::of(entry) == exact)
            {
                return Duplicate::Exact(id);
            }
            if let Some(&(id, _)) = candidates.and_then(|candidates| candidates.first()) {
                return Duplicate::Likely(id);
            }
            match seen.get(&exact) {
                Some(&earlier) => Duplicate::Repeat(earlier),
                None => {
                    seen.insert(exact, index);
                    Duplicate::New
                }
            }
        })
        .collect()
}

fn key(entry: &Entry) -> (Date, Eur) {
    (entry.paid_on, entry.amount.get())
}

/// What makes two payments exact duplicates.
#[derive(PartialEq, Eq, Hash)]
struct Exact {
    paid_on: Date,
    amount: Eur,
    kind: EntryKind,
    description: Option<String>,
}

impl Exact {
    fn of(entry: &Entry) -> Self {
        Self {
            paid_on: entry.paid_on,
            amount: entry.amount.get(),
            kind: entry.kind,
            description: entry
                .description
                .as_ref()
                .map(|description| normalise_description(description.as_str())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::entry::{Description, PaymentAmount};

    fn entry(kind: EntryKind, day: i8, cents: i64, description: &str) -> Entry {
        Entry {
            reference: None,
            kind,
            paid_on: Date::new(2026, 3, day).unwrap(),
            amount: PaymentAmount::new(Eur::from_cents(cents)).unwrap(),
            description: Some(Description::parse(description).unwrap()),
        }
    }

    use EntryKind::{Expense, Receipt};

    #[test]
    fn descriptions_compare_without_case_and_spacing() {
        assert_eq!(normalise_description("  Miete\t März \n"), "miete märz");
        assert_eq!(
            normalise_description("SVWZ+Rechnung 14"),
            "svwz+rechnung 14"
        );
    }

    #[test]
    fn without_existing_entries_every_distinct_row_is_new() {
        let a = entry(Expense, 1, 4_990, "Software");
        let b = entry(Receipt, 2, 120_000, "Honorar");
        let states = classify::<u8>(&[&a, &b], []);
        assert_eq!(states, [Duplicate::New, Duplicate::New]);
    }

    #[test]
    fn an_existing_entry_with_everything_equal_is_an_exact_duplicate() {
        let stored = entry(Expense, 1, 4_990, "Software  Abo");
        let row = entry(Expense, 1, 4_990, "software abo");
        assert_eq!(classify(&[&row], [(7, &stored)]), [Duplicate::Exact(7)]);
    }

    #[test]
    fn same_date_and_amount_is_a_likely_duplicate() {
        let stored = entry(Expense, 1, 4_990, "Software");
        let other_text = entry(Expense, 1, 4_990, "Lizenz");
        let other_kind = entry(Receipt, 1, 4_990, "Software");
        assert_eq!(
            classify(&[&other_text, &other_kind], [(7, &stored)]),
            [Duplicate::Likely(7), Duplicate::Likely(7)]
        );
    }

    #[test]
    fn another_day_or_amount_is_new() {
        let stored = entry(Expense, 1, 4_990, "Software");
        let next_day = entry(Expense, 2, 4_990, "Software");
        let other_amount = entry(Expense, 1, 4_991, "Software");
        assert_eq!(
            classify(&[&next_day, &other_amount], [(7, &stored)]),
            [Duplicate::New, Duplicate::New]
        );
    }

    #[test]
    fn an_exact_match_is_preferred_over_an_earlier_likely_one() {
        let likely = entry(Expense, 1, 4_990, "Lizenz");
        let exact = entry(Expense, 1, 4_990, "Software");
        let row = entry(Expense, 1, 4_990, "Software");
        assert_eq!(
            classify(&[&row], [(1, &likely), (2, &exact)]),
            [Duplicate::Exact(2)]
        );
    }

    #[test]
    fn the_first_likely_match_is_named() {
        let first = entry(Expense, 1, 4_990, "Lizenz");
        let second = entry(Receipt, 1, 4_990, "Erstattung");
        let row = entry(Expense, 1, 4_990, "Software");
        assert_eq!(
            classify(&[&row], [(1, &first), (2, &second)]),
            [Duplicate::Likely(1)]
        );
    }

    #[test]
    fn a_repeated_row_names_its_first_occurrence() {
        let a = entry(Expense, 1, 350, "Kaffee");
        let b = entry(Expense, 1, 350, "KAFFEE");
        let c = entry(Expense, 1, 350, "Kaffee");
        let states = classify::<u8>(&[&a, &b, &c], []);
        assert_eq!(
            states,
            [Duplicate::New, Duplicate::Repeat(0), Duplicate::Repeat(0)]
        );
    }

    #[test]
    fn rows_sharing_only_date_and_amount_are_both_new() {
        let a = entry(Expense, 1, 1_000, "Porto");
        let b = entry(Expense, 1, 1_000, "Druckerpapier");
        let receipt = entry(Receipt, 1, 1_000, "Porto");
        assert_eq!(
            classify::<u8>(&[&a, &b, &receipt], []),
            [Duplicate::New, Duplicate::New, Duplicate::New]
        );
    }

    #[test]
    fn a_row_matching_a_stored_entry_is_not_also_counted_as_a_repeat() {
        let stored = entry(Expense, 1, 350, "Kaffee");
        let a = entry(Expense, 1, 350, "Kaffee");
        let b = entry(Expense, 1, 350, "Kaffee");
        assert_eq!(
            classify(&[&a, &b], [(7, &stored)]),
            [Duplicate::Exact(7), Duplicate::Exact(7)]
        );
    }
}

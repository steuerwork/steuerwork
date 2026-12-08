//! The profit of the EÜR (Einnahmenüberschussrechnung) in the narrow
//! supported scope.
//!
//! Within that scope the profit is the sum of the business receipts
//! received in the tax year minus the sum of the business expenses paid in
//! it (§ 4 Abs. 3 Satz 1 and § 11 EStG). The interview keeps out every
//! case in which more would be needed, such as assets, VAT or payments
//! around the turn of the year, so this module refuses to calculate unless
//! the interview confirms the case is within scope.

use jiff::civil::Date;

use super::{Rule, Source};
use crate::domain::eligibility::{self, Eligibility};
use crate::domain::entry::{Entry, EntryKind};
use crate::domain::money::Eur;
use crate::domain::period::TaxYear;

static ESTG_4: Source = Source {
    id: "de.estg.4",
    title: "§ 4 EStG",
    url: "https://www.gesetze-im-internet.de/estg/__4.html",
    retrieved: Date::constant(2026, 12, 3),
    snapshot_sha256: "ded1ea200fc1729d1c7ab915339526e8e503c8c8fe1d3c1c8c2baf343e2e732a",
};

static ESTG_11: Source = Source {
    id: "de.estg.11",
    title: "§ 11 EStG",
    url: "https://www.gesetze-im-internet.de/estg/__11.html",
    retrieved: Date::constant(2026, 12, 3),
    snapshot_sha256: "2a8f902ba7576cebfd15f6a6c60231a3281e3482cc7bf062e4486bb0041a7f6c",
};

static RULES_2026: Rules = Rules {
    year: 2026,
    receipts_in_year: Rule {
        id: "eur.receipts-in-year",
        version: 1,
        citation: "§ 11 Abs. 1 Satz 1 EStG",
        source: &ESTG_11,
        article: "eur-gewinn",
    },
    expenses_in_year: Rule {
        id: "eur.expenses-in-year",
        version: 1,
        citation: "§ 11 Abs. 2 Satz 1 EStG",
        source: &ESTG_11,
        article: "eur-gewinn",
    },
    profit: Rule {
        id: "eur.profit",
        version: 1,
        citation: "§ 4 Abs. 3 Satz 1 EStG",
        source: &ESTG_4,
        article: "eur-gewinn",
    },
};

/// The rules of the EÜR for one tax year.
#[derive(Debug, PartialEq, Eq)]
pub struct Rules {
    year: u16,
    /// Receipts count in the year they were received.
    pub receipts_in_year: Rule,
    /// Expenses count in the year they were paid.
    pub expenses_in_year: Rule,
    /// Profit is receipts minus expenses.
    pub profit: Rule,
}

impl Rules {
    /// The rules for `year`, if SteuerWork has any.
    pub fn for_year(year: TaxYear) -> Option<&'static Self> {
        [&RULES_2026]
            .into_iter()
            .find(|rules| rules.year == year.get())
    }

    /// The rules of every tax year SteuerWork has rules for.
    pub fn all() -> [&'static Self; 1] {
        [&RULES_2026]
    }

    pub fn year(&self) -> TaxYear {
        // Only valid years are ever written into the statics above, which
        // a test checks.
        TaxYear::new(i32::from(self.year)).unwrap_or_else(|_| unreachable!())
    }
}

/// A sum of payments and how many there were.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sum {
    pub amount: Eur,
    pub count: usize,
}

/// What a step of the trace works out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quantity {
    /// Sum of the business receipts (Betriebseinnahmen).
    Receipts,
    /// Sum of the business expenses (Betriebsausgaben).
    Expenses,
    /// Profit, or loss if negative.
    Profit,
}

/// One step of the calculation: what it worked out, under which rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub quantity: Quantity,
    pub value: Eur,
    pub rule: &'static Rule,
}

/// Something the result relies on that SteuerWork can't check itself.
/// Each is shown with the result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Assumption {
    /// Every payment of the year has been entered, and none twice.
    AllPaymentsEntered,
    /// Every entry is a business payment of the activity, not a private
    /// one. Money passed on in someone else's name (durchlaufende Posten)
    /// is kept out by the interview instead.
    OnlyBusinessPayments,
}

/// The profit of the EÜR and how it came about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Calculation {
    pub year: TaxYear,
    pub receipts: Sum,
    pub expenses: Sum,
    /// Receipts minus expenses. Negative for a loss; zero only when the
    /// two sums are equal.
    pub profit: Eur,
    /// The steps in the order they were taken.
    pub trace: [Step; 3],
    pub assumptions: [Assumption; 2],
}

/// Why no profit can be calculated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Blocker {
    /// The interview does not confirm the case is within scope.
    Interview(eligibility::Issue),
    /// Entries paid outside the tax year. They belong to another year,
    /// and silently leaving them out could hide a mistake.
    PaidInOtherYear { count: usize },
    /// A sum is too large to represent. With the limit on each amount
    /// this needs more than 92 million entries, so it is not tested.
    TooLarge,
}

/// The result: a profit, or every reason there is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Calculated(Calculation),
    /// Never empty.
    Blocked(Vec<Blocker>),
}

/// Calculates the profit from the entries that count, under the rules of
/// one year.
///
/// `entries` are the entries that count: the latest version of each,
/// without cancelled ones. `eligibility` is the interview's result for the
/// same case and year.
pub fn calculate(rules: &'static Rules, eligibility: &Eligibility, entries: &[Entry]) -> Outcome {
    let year = rules.year();
    let mut blockers: Vec<Blocker> = eligibility
        .issues
        .iter()
        .copied()
        .map(Blocker::Interview)
        .collect();
    let elsewhere = entries.iter().filter(|entry| !entry.paid_in(year)).count();
    if elsewhere > 0 {
        blockers.push(Blocker::PaidInOtherYear { count: elsewhere });
    }
    let receipts = sum(entries, EntryKind::Receipt);
    let expenses = sum(entries, EntryKind::Expense);
    let profit = match (receipts, expenses) {
        (Some(receipts), Some(expenses)) => receipts.amount.checked_sub(expenses.amount).ok(),
        _ => None,
    };
    let (Some(receipts), Some(expenses), Some(profit)) = (receipts, expenses, profit) else {
        blockers.push(Blocker::TooLarge);
        return Outcome::Blocked(blockers);
    };
    if !blockers.is_empty() {
        return Outcome::Blocked(blockers);
    }
    Outcome::Calculated(Calculation {
        year,
        receipts,
        expenses,
        profit,
        trace: [
            Step {
                quantity: Quantity::Receipts,
                value: receipts.amount,
                rule: &rules.receipts_in_year,
            },
            Step {
                quantity: Quantity::Expenses,
                value: expenses.amount,
                rule: &rules.expenses_in_year,
            },
            Step {
                quantity: Quantity::Profit,
                value: profit,
                rule: &rules.profit,
            },
        ],
        assumptions: [
            Assumption::AllPaymentsEntered,
            Assumption::OnlyBusinessPayments,
        ],
    })
}

/// The sum of the entries of one kind, or `None` if it overflows.
fn sum(entries: &[Entry], kind: EntryKind) -> Option<Sum> {
    entries
        .iter()
        .filter(|entry| entry.kind == kind)
        .try_fold(Sum::default(), |sum, entry| {
            Some(Sum {
                amount: sum.amount.checked_add(entry.amount.get()).ok()?,
                count: sum.count + 1,
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::eligibility::{Issue, Question};
    use crate::domain::entry::{Description, PaymentAmount};
    use crate::domain::fact::Fact;

    // Expected values in these tests are worked out by hand from the
    // inputs, never by running the code under test.

    fn rules() -> &'static Rules {
        Rules::for_year(TaxYear::new(2026).unwrap()).unwrap()
    }

    fn eligible() -> Eligibility {
        eligibility::check(TaxYear::new(2026).ok(), |q| {
            Fact::Known(q.supported_answer())
        })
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

    fn receipt(month: i8, cents: i64) -> Entry {
        entry(EntryKind::Receipt, Date::constant(2026, month, 15), cents)
    }

    fn expense(month: i8, cents: i64) -> Entry {
        entry(EntryKind::Expense, Date::constant(2026, month, 15), cents)
    }

    fn calculated(entries: &[Entry]) -> Calculation {
        match calculate(rules(), &eligible(), entries) {
            Outcome::Calculated(calculation) => calculation,
            Outcome::Blocked(blockers) => panic!("blocked: {blockers:?}"),
        }
    }

    fn blockers(eligibility: &Eligibility, entries: &[Entry]) -> Vec<Blocker> {
        match calculate(rules(), eligibility, entries) {
            Outcome::Calculated(calculation) => panic!("calculated: {calculation:?}"),
            Outcome::Blocked(blockers) => blockers,
        }
    }

    #[test]
    fn freelancer_with_30000_receipts_and_6000_expenses_makes_24000() {
        // 18,000 + 12,000 = 30,000 received; 4,500 + 1,500 = 6,000 paid;
        // 30,000 − 6,000 = 24,000.
        let calculation = calculated(&[
            receipt(3, 1_800_000),
            expense(4, 450_000),
            receipt(9, 1_200_000),
            expense(11, 150_000),
        ]);
        assert_eq!(calculation.year, TaxYear::new(2026).unwrap());
        assert_eq!(
            calculation.receipts,
            Sum {
                amount: Eur::from_cents(3_000_000),
                count: 2
            }
        );
        assert_eq!(
            calculation.expenses,
            Sum {
                amount: Eur::from_cents(600_000),
                count: 2
            }
        );
        assert_eq!(calculation.profit, Eur::from_cents(2_400_000));
    }

    #[test]
    fn trace_names_each_step_with_its_rule_and_source() {
        let calculation = calculated(&[receipt(1, 3_000_000), expense(2, 600_000)]);
        let steps: Vec<_> = calculation
            .trace
            .iter()
            .map(|step| {
                (
                    step.quantity,
                    step.value.cents(),
                    step.rule.id,
                    step.rule.citation,
                    step.rule.source.id,
                )
            })
            .collect();
        assert_eq!(
            steps,
            [
                (
                    Quantity::Receipts,
                    3_000_000,
                    "eur.receipts-in-year",
                    "§ 11 Abs. 1 Satz 1 EStG",
                    "de.estg.11"
                ),
                (
                    Quantity::Expenses,
                    600_000,
                    "eur.expenses-in-year",
                    "§ 11 Abs. 2 Satz 1 EStG",
                    "de.estg.11"
                ),
                (
                    Quantity::Profit,
                    2_400_000,
                    "eur.profit",
                    "§ 4 Abs. 3 Satz 1 EStG",
                    "de.estg.4"
                ),
            ]
        );
        assert_eq!(
            calculation.assumptions,
            [
                Assumption::AllPaymentsEntered,
                Assumption::OnlyBusinessPayments
            ]
        );
    }

    #[test]
    fn cents_are_exact() {
        // 0.10 + 0.20 = 0.30 received; 0.30 − 0.01 = 0.29.
        let calculation = calculated(&[receipt(5, 10), receipt(5, 20), expense(5, 1)]);
        assert_eq!(calculation.receipts.amount, Eur::from_cents(30));
        assert_eq!(calculation.profit, Eur::from_cents(29));
    }

    #[test]
    fn a_loss_keeps_its_sign() {
        // 1,000.00 − 2,500.50 = −1,500.50.
        let calculation = calculated(&[receipt(6, 100_000), expense(6, 250_050)]);
        assert_eq!(calculation.profit, Eur::from_cents(-150_050));
    }

    #[test]
    fn equal_sums_give_a_computed_zero() {
        let calculation = calculated(&[receipt(7, 50_000), expense(8, 50_000)]);
        assert_eq!(calculation.profit, Eur::ZERO);
        assert_eq!(calculation.receipts.count, 1);
        assert_eq!(calculation.expenses.count, 1);
    }

    #[test]
    fn no_entries_count_as_nothing_received_and_nothing_paid() {
        // Whether every payment was entered is an assumption shown with
        // the result, not something the calculation can tell.
        let calculation = calculated(&[]);
        assert_eq!(calculation.receipts, Sum::default());
        assert_eq!(calculation.expenses, Sum::default());
        assert_eq!(calculation.profit, Eur::ZERO);
        assert!(
            calculation
                .assumptions
                .contains(&Assumption::AllPaymentsEntered)
        );
    }

    #[test]
    fn first_and_last_day_of_the_year_count() {
        let calculation = calculated(&[
            entry(EntryKind::Receipt, Date::constant(2026, 1, 1), 100),
            entry(EntryKind::Expense, Date::constant(2026, 12, 31), 40),
        ]);
        assert_eq!(calculation.profit, Eur::from_cents(60));
    }

    #[test]
    fn payments_from_another_year_block_instead_of_dropping_out() {
        // An invoice from December 2026 paid in January 2027 is a 2027
        // receipt. In a 2026 case it is an error to point out.
        let entries = [
            receipt(12, 100_000),
            entry(EntryKind::Receipt, Date::constant(2027, 1, 5), 50_000),
            entry(EntryKind::Expense, Date::constant(2025, 12, 31), 2_000),
        ];
        assert_eq!(
            blockers(&eligible(), &entries),
            [Blocker::PaidInOtherYear { count: 2 }]
        );
    }

    #[test]
    fn a_missing_answer_blocks() {
        let eligibility = eligibility::check(TaxYear::new(2026).ok(), |q| {
            if q == Question::Loans {
                Fact::Missing
            } else {
                Fact::Known(q.supported_answer())
            }
        });
        assert_eq!(
            blockers(&eligibility, &[receipt(1, 100)]),
            [Blocker::Interview(Issue::Unanswered(Question::Loans))]
        );
    }

    #[test]
    fn an_unknown_answer_blocks() {
        let eligibility = eligibility::check(TaxYear::new(2026).ok(), |q| {
            if q == Question::MixedUse {
                Fact::Unknown
            } else {
                Fact::Known(q.supported_answer())
            }
        });
        assert_eq!(
            blockers(&eligibility, &[]),
            [Blocker::Interview(Issue::Unresolved(Question::MixedUse))]
        );
    }

    #[test]
    fn an_answer_outside_the_scope_blocks() {
        let eligibility = eligibility::check(TaxYear::new(2026).ok(), |q| {
            Fact::Known(if q == Question::LongLivedAssets {
                true
            } else {
                q.supported_answer()
            })
        });
        assert_eq!(
            blockers(&eligibility, &[receipt(1, 100)]),
            [Blocker::Interview(Issue::OutOfScope(
                Question::LongLivedAssets
            ))]
        );
    }

    #[test]
    fn an_unanswered_interview_blocks_with_every_question() {
        let eligibility = eligibility::check(TaxYear::new(2026).ok(), |_| Fact::Missing);
        let blockers = blockers(&eligibility, &[receipt(1, 100)]);
        assert_eq!(blockers.len(), Question::ALL.len());
        assert!(
            blockers
                .iter()
                .all(|b| matches!(b, Blocker::Interview(Issue::Unanswered(_))))
        );
    }

    #[test]
    fn every_reason_is_reported_together() {
        let eligibility = eligibility::check(TaxYear::new(2026).ok(), |q| {
            if q == Question::Freelance {
                Fact::Unknown
            } else {
                Fact::Known(q.supported_answer())
            }
        });
        let entries = [entry(EntryKind::Receipt, Date::constant(2027, 1, 1), 100)];
        assert_eq!(
            blockers(&eligibility, &entries),
            [
                Blocker::Interview(Issue::Unresolved(Question::Freelance)),
                Blocker::PaidInOtherYear { count: 1 },
            ]
        );
    }

    #[test]
    fn rules_exist_exactly_for_the_supported_years() {
        let years: Vec<u16> = Rules::all().iter().map(|r| r.year().get()).collect();
        assert_eq!(years, eligibility::SUPPORTED_YEARS);
        assert!(Rules::for_year(TaxYear::new(2025).unwrap()).is_none());
        assert!(Rules::for_year(TaxYear::new(2027).unwrap()).is_none());
    }

    /// The `key = "value"` and `key = number` lines of each `[[table]]`
    /// block of a TOML file, enough for the flat files in `rules/`.
    fn blocks<'a>(toml: &'a str, table: &str) -> Vec<Vec<(&'a str, &'a str)>> {
        let header = format!("[[{table}]]");
        let mut blocks = Vec::new();
        let mut current: Option<Vec<_>> = None;
        for line in toml.lines() {
            if line.starts_with("[[") {
                blocks.extend(current.take());
                if line == header {
                    current = Some(Vec::new());
                }
            } else if let (Some(block), Some((key, value))) =
                (current.as_mut(), line.split_once(" = "))
            {
                block.push((key, value.trim_matches('"')));
            }
        }
        blocks.extend(current);
        blocks
    }

    fn value<'a>(block: &[(&str, &'a str)], key: &str) -> &'a str {
        block
            .iter()
            .find(|(k, _)| *k == key)
            .map_or_else(|| panic!("no {key} in {block:?}"), |(_, v)| *v)
    }

    #[test]
    fn rules_match_their_record_in_the_rules_directory() {
        let toml = include_str!("../../rules/2026/eur.toml");
        let recorded = blocks(toml, "rule");
        let rules = rules();
        let ours = [
            &rules.receipts_in_year,
            &rules.expenses_in_year,
            &rules.profit,
        ];
        assert_eq!(recorded.len(), ours.len());
        for rule in ours {
            let block = recorded
                .iter()
                .find(|block| value(block, "id") == rule.id)
                .unwrap_or_else(|| panic!("{} not recorded", rule.id));
            assert_eq!(value(block, "version"), rule.version.to_string());
            assert_eq!(value(block, "period"), "2026");
            assert_eq!(value(block, "jurisdiction"), "DE");
            assert_eq!(value(block, "citation"), rule.citation);
            assert_eq!(value(block, "source"), rule.source.id);
            assert_eq!(value(block, "article"), rule.article);
        }
        let article = include_str!("../../knowledge/de-DE/eur-gewinn.md");
        assert!(article.starts_with("---\narticle_id: eur-gewinn\n"));
        assert!(
            article.contains("rules: [eur.receipts-in-year, eur.expenses-in-year, eur.profit]")
        );
        let sources = blocks(toml, "source");
        assert_eq!(sources.len(), 2);
        for source in [&ESTG_4, &ESTG_11] {
            let block = sources
                .iter()
                .find(|block| value(block, "id") == source.id)
                .unwrap_or_else(|| panic!("{} not recorded", source.id));
            assert_eq!(value(block, "url"), source.url);
            assert_eq!(value(block, "retrieved"), source.retrieved.to_string());
            assert_eq!(value(block, "textdaten_sha256"), source.snapshot_sha256);
        }
    }
}

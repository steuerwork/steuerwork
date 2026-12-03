//! Whether a case lies within the scope SteuerWork supports.
//!
//! The first supported scope is narrow: an EÜR for one tax year, prepared
//! by a person living in Germany for one established freelance activity
//! under the Kleinunternehmer rules, with only simple paid receipts and
//! ordinary paid expenses (see the scenario in `coverage.toml`). Each
//! question below asks the user to confirm one fact that this scope
//! depends on. SteuerWork decides nothing from thresholds here: it does not
//! work out whether the Kleinunternehmer rules apply, it asks.
//!
//! The check is deliberately cautious. Anything other than the answer that
//! fits the scope keeps the case out of it, and so does "weiß nicht": an
//! unclear fact may well matter, so it has to be cleared up first.

use super::fact::Fact;
use super::period::TaxYear;

/// The tax years the supported scope covers. Matches the `period` of the
/// scenario in `coverage.toml`.
pub const SUPPORTED_YEARS: &[u16] = &[2026];

/// One yes/no question of the eligibility interview.
///
/// The variants are in the order the interview asks them. Their keys are
/// stable identifiers for storage; never change one that has been stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Question {
    /// The activity belongs to one person, not to a partnership or company.
    SoleProprietor,
    /// Residence or habitual abode in Germany for the whole year.
    ResidentAllYear,
    /// The activity is freelance (selbständige Arbeit), not a trade.
    Freelance,
    /// It is the person's only self-employed or trade activity.
    SingleActivity,
    /// It existed before the year and continued throughout it.
    EstablishedAllYear,
    /// Profit is determined by EÜR, not by balance sheet.
    CashBasisAccounting,
    /// The Kleinunternehmer rules applied all year, without a waiver.
    SmallBusinessAllYear,
    /// VAT was due despite them, for example under reverse charge.
    VatDespiteSmallBusiness,
    /// Business partners abroad or amounts in a foreign currency.
    ForeignTransactions,
    /// Receipts other than money, such as goods or services in kind.
    NonCashReceipts,
    /// Money received or paid in someone else's name and for their
    /// account (durchlaufende Posten).
    PassThroughItems,
    /// Items used for more than one year were bought, used or sold.
    LongLivedAssets,
    /// Expenses for things also used privately.
    MixedUse,
    /// Expenses with special rules: hospitality, gifts, travel, car, home office.
    SpecialExpenses,
    /// Loans or credit connected with the activity.
    Loans,
    /// Regularly recurring payments around a turn of the year.
    YearBoundaryPayments,
}

impl Question {
    /// Every question, in interview order.
    pub const ALL: [Self; 16] = [
        Self::SoleProprietor,
        Self::ResidentAllYear,
        Self::Freelance,
        Self::SingleActivity,
        Self::EstablishedAllYear,
        Self::CashBasisAccounting,
        Self::SmallBusinessAllYear,
        Self::VatDespiteSmallBusiness,
        Self::ForeignTransactions,
        Self::NonCashReceipts,
        Self::PassThroughItems,
        Self::LongLivedAssets,
        Self::MixedUse,
        Self::SpecialExpenses,
        Self::Loans,
        Self::YearBoundaryPayments,
    ];

    /// The stable identifier under which the answer is stored.
    pub const fn key(self) -> &'static str {
        match self {
            Self::SoleProprietor => "sole_proprietor",
            Self::ResidentAllYear => "resident_all_year",
            Self::Freelance => "freelance",
            Self::SingleActivity => "single_activity",
            Self::EstablishedAllYear => "established_all_year",
            Self::CashBasisAccounting => "cash_basis_accounting",
            Self::SmallBusinessAllYear => "small_business_all_year",
            Self::VatDespiteSmallBusiness => "vat_despite_small_business",
            Self::ForeignTransactions => "foreign_transactions",
            Self::NonCashReceipts => "non_cash_receipts",
            Self::PassThroughItems => "pass_through_items",
            Self::LongLivedAssets => "long_lived_assets",
            Self::MixedUse => "mixed_use",
            Self::SpecialExpenses => "special_expenses",
            Self::Loans => "loans",
            Self::YearBoundaryPayments => "year_boundary_payments",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|question| question.key() == key)
    }

    /// The answer that keeps a case within the supported scope.
    pub const fn supported_answer(self) -> bool {
        match self {
            Self::SoleProprietor
            | Self::ResidentAllYear
            | Self::Freelance
            | Self::SingleActivity
            | Self::EstablishedAllYear
            | Self::CashBasisAccounting
            | Self::SmallBusinessAllYear => true,
            Self::VatDespiteSmallBusiness
            | Self::ForeignTransactions
            | Self::NonCashReceipts
            | Self::PassThroughItems
            | Self::LongLivedAssets
            | Self::MixedUse
            | Self::SpecialExpenses
            | Self::Loans
            | Self::YearBoundaryPayments => false,
        }
    }

    /// The question after this one, if any.
    pub fn next(self) -> Option<Self> {
        let index = Self::ALL.iter().position(|&q| q == self)?;
        Self::ALL.get(index + 1).copied()
    }
}

/// Why a case is not, or not yet, within the supported scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Issue {
    /// The case has no tax year.
    YearMissing,
    /// SteuerWork has no rules for this year.
    YearUnsupported(TaxYear),
    /// The question has not been answered yet.
    Unanswered(Question),
    /// Answered with "weiß nicht"; it needs clearing up.
    Unresolved(Question),
    /// The answer puts the case outside the supported scope.
    OutOfScope(Question),
}

/// The overall result of the check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Every fact the scope depends on is confirmed.
    Supported,
    /// Nothing rules the case out so far, but answers are missing or
    /// unclear. Either still blocks the case.
    Open,
    /// At least one fact puts the case outside the supported scope.
    Unsupported,
}

/// The outcome of checking a case against the supported scope.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Eligibility {
    /// Every reason the case is not within scope, in interview order. Empty
    /// exactly when the case is supported.
    pub issues: Vec<Issue>,
}

impl Eligibility {
    pub fn status(&self) -> Status {
        let rules_out = |issue: &Issue| {
            matches!(
                issue,
                Issue::YearMissing | Issue::YearUnsupported(_) | Issue::OutOfScope(_)
            )
        };
        if self.issues.is_empty() {
            Status::Supported
        } else if self.issues.iter().any(rules_out) {
            Status::Unsupported
        } else {
            Status::Open
        }
    }

    /// The first question that still needs an answer or a clearer one.
    pub fn next_open(&self) -> Option<Question> {
        self.issues.iter().find_map(|issue| match issue {
            Issue::Unanswered(question) | Issue::Unresolved(question) => Some(*question),
            _ => None,
        })
    }
}

/// Checks a case. `answer` gives the stored answer to each question.
///
/// Pure: no storage, clock or network. The same year and answers always
/// give the same result.
pub fn check(tax_year: Option<TaxYear>, answer: impl Fn(Question) -> Fact<bool>) -> Eligibility {
    let mut issues = Vec::new();
    match tax_year {
        None => issues.push(Issue::YearMissing),
        Some(year) if !SUPPORTED_YEARS.contains(&year.get()) => {
            issues.push(Issue::YearUnsupported(year));
        }
        Some(_) => {}
    }
    for question in Question::ALL {
        let issue = match answer(question) {
            Fact::Known(value) if value == question.supported_answer() => continue,
            Fact::Known(_) => Issue::OutOfScope(question),
            Fact::Missing => Issue::Unanswered(question),
            // No question here can be "not applicable". Should one ever be
            // stored as such, it is treated like "weiß nicht": never as a
            // confirmation.
            Fact::Unknown | Fact::NotApplicable => Issue::Unresolved(question),
        };
        issues.push(issue);
    }
    Eligibility { issues }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn year(year: i32) -> Option<TaxYear> {
        Some(TaxYear::new(year).unwrap())
    }

    /// Answers that fit the scope, except for the given overrides.
    fn fitting_except(
        overrides: &[(Question, Fact<bool>)],
    ) -> impl Fn(Question) -> Fact<bool> + '_ {
        move |question| {
            overrides
                .iter()
                .find(|(q, _)| *q == question)
                .map(|(_, fact)| *fact)
                .unwrap_or(Fact::Known(question.supported_answer()))
        }
    }

    #[test]
    fn a_case_that_fits_every_question_is_supported() {
        let result = check(year(2026), fitting_except(&[]));
        assert_eq!(result.issues, []);
        assert_eq!(result.status(), Status::Supported);
        assert_eq!(result.next_open(), None);
    }

    #[test]
    fn a_new_case_has_every_question_open() {
        let result = check(year(2026), |_| Fact::Missing);
        let expected: Vec<_> = Question::ALL.into_iter().map(Issue::Unanswered).collect();
        assert_eq!(result.issues, expected);
        assert_eq!(result.status(), Status::Open);
        assert_eq!(result.next_open(), Some(Question::SoleProprietor));
    }

    #[test]
    fn each_other_answer_rules_the_case_out() {
        for question in Question::ALL {
            let other = Fact::Known(!question.supported_answer());
            let result = check(year(2026), fitting_except(&[(question, other)]));
            assert_eq!(result.issues, [Issue::OutOfScope(question)], "{question:?}");
            assert_eq!(result.status(), Status::Unsupported, "{question:?}");
        }
    }

    #[test]
    fn unknown_blocks_but_can_be_cleared_up() {
        for question in Question::ALL {
            let result = check(year(2026), fitting_except(&[(question, Fact::Unknown)]));
            assert_eq!(result.issues, [Issue::Unresolved(question)], "{question:?}");
            assert_eq!(result.status(), Status::Open, "{question:?}");
            assert_eq!(result.next_open(), Some(question));
        }
    }

    #[test]
    fn not_applicable_never_counts_as_confirmed() {
        let question = Question::MixedUse;
        let result = check(
            year(2026),
            fitting_except(&[(question, Fact::NotApplicable)]),
        );
        assert_eq!(result.issues, [Issue::Unresolved(question)]);
    }

    #[test]
    fn missing_is_not_taken_as_no() {
        // "No" fits for this question; not answering it must not.
        let question = Question::LongLivedAssets;
        assert!(!question.supported_answer());
        let result = check(year(2026), fitting_except(&[(question, Fact::Missing)]));
        assert_eq!(result.issues, [Issue::Unanswered(question)]);
    }

    #[test]
    fn other_years_are_unsupported_not_invalid() {
        for other in [2025, 2027] {
            let result = check(year(other), fitting_except(&[]));
            assert_eq!(
                result.issues,
                [Issue::YearUnsupported(year(other).unwrap())]
            );
            assert_eq!(result.status(), Status::Unsupported);
        }
    }

    #[test]
    fn a_missing_year_rules_the_case_out() {
        let result = check(None, fitting_except(&[]));
        assert_eq!(result.issues, [Issue::YearMissing]);
        assert_eq!(result.status(), Status::Unsupported);
    }

    #[test]
    fn every_issue_is_reported_in_interview_order() {
        let result = check(
            year(2025),
            fitting_except(&[
                (Question::Loans, Fact::Known(true)),
                (Question::Freelance, Fact::Unknown),
                (Question::MixedUse, Fact::Missing),
            ]),
        );
        assert_eq!(
            result.issues,
            [
                Issue::YearUnsupported(year(2025).unwrap()),
                Issue::Unresolved(Question::Freelance),
                Issue::Unanswered(Question::MixedUse),
                Issue::OutOfScope(Question::Loans),
            ]
        );
        // Being ruled out wins over open questions.
        assert_eq!(result.status(), Status::Unsupported);
        assert_eq!(result.next_open(), Some(Question::Freelance));
    }

    #[test]
    fn keys_are_unique_and_round_trip() {
        for question in Question::ALL {
            assert_eq!(Question::from_key(question.key()), Some(question));
        }
        let mut keys: Vec<_> = Question::ALL.iter().map(|q| q.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), Question::ALL.len());
        assert_eq!(Question::from_key("unknown_question"), None);
    }

    #[test]
    fn all_lists_the_variants_in_declaration_order() {
        let mut sorted = Question::ALL;
        sorted.sort_unstable();
        assert_eq!(sorted, Question::ALL);
    }

    #[test]
    fn next_walks_through_all_questions() {
        let mut walked = vec![Question::ALL[0]];
        while let Some(next) = walked.last().unwrap().next() {
            walked.push(next);
        }
        assert_eq!(walked, Question::ALL);
    }

    #[test]
    fn supported_years_match_the_capability_register() {
        let register = include_str!("../../coverage.toml");
        let periods: Vec<u16> = register
            .lines()
            .filter_map(|line| line.strip_prefix("period = "))
            .map(|value| value.trim().parse().unwrap())
            .collect();
        assert_eq!(periods, SUPPORTED_YEARS);
    }
}

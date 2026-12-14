//! The summary of a case to print or keep: what the case is, the result
//! or why there is none, every payment that counts, the interview's
//! answers and the rules and sources behind the result.
//!
//! Like the calculation page it does no arithmetic of its own: the sums
//! are the engine's when it calculated, otherwise those of the recorded
//! entries, and the page says which. It is no official form and names no
//! form lines, since their mapping has not been officially verified.

use askama::Template;
use axum::extract::{Path, State};
use axum::http::Uri;
use axum::response::Response;
use sha2::{Digest, Sha256};

use super::calculation::{self, Breakdown, Payment, Reason};
use super::interview::{AnswerState, answer_label};
use super::interview_text::text;
use super::{AppState, Nav, Shell, Theme, Viewer, database_error, internal_error, render};
use crate::domain::eligibility::{self, Question};
use crate::domain::entry::{EntryKind, Totals};
use crate::domain::fact::Fact;
use crate::domain::money::Eur;
use crate::domain::period::TaxYear;
use crate::german;
use crate::persistence::cases::CaseId;
use crate::persistence::eligibility::Answers;
use crate::persistence::entries::{self, Current};
use crate::tax::eur::{Outcome, Rules};

pub(super) fn url(case: CaseId) -> String {
    format!("/cases/{case}/summary")
}

/// The counted payments of one kind with their sum.
struct PaymentList {
    /// The anchor and caption id.
    id: &'static str,
    title: &'static str,
    payments: Vec<Payment>,
    /// „2 Zahlungen“.
    count: String,
    total: String,
}

/// One question of the interview with its answer.
struct AnswerRow {
    title: &'static str,
    answer: &'static str,
    state: AnswerState,
}

#[derive(Template)]
#[template(path = "summary.html")]
struct Page {
    shell: Shell,
    label: String,
    year: Option<TaxYear>,
    version: &'static str,
    code: String,
    overview_url: String,
    calculation_url: String,
    /// The CSV file of the payments, when there is any.
    payments_csv_url: Option<String>,
    /// The JSON file of the whole case.
    case_file_url: String,
    /// Some reason rules the case out, not just something still to do.
    unsupported: bool,
    reasons: Vec<Reason>,
    result: Option<Breakdown>,
    /// Whether the sums below are the engine's („berechnet“) or only
    /// those of the recorded entries („erfasst“).
    calculated: bool,
    lists: [PaymentList; 2],
    cancelled: usize,
    answers: Vec<AnswerRow>,
}

pub(super) async fn show(
    State(state): State<AppState>,
    viewer: Viewer,
    uri: Uri,
    Path(case): Path<String>,
) -> Response {
    let (case, answers) = match super::interview::load(&state, &case).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let current = match entries::list(&state.pool, state.tenant, case.id).await {
        Ok(current) => current,
        Err(err) => return database_error(&err),
    };
    let counted = super::entries::counted(&current);
    let Ok(recorded) = Totals::of(&counted) else {
        return internal_error();
    };
    let eligibility = eligibility::check(case.tax_year, |q| answers.get(q));
    let outcome = calculation::outcome(case.tax_year, &eligibility, &counted);
    let entries_url = super::entries::list_url(case.id);
    let (unsupported, reasons, result, totals) = match &outcome {
        Outcome::Calculated(calculation) => (
            false,
            Vec::new(),
            Some(calculation::breakdown(case.id, calculation, &current)),
            Totals {
                receipts: calculation.receipts.amount,
                expenses: calculation.expenses.amount,
            },
        ),
        Outcome::Blocked(blockers) => (
            blockers.iter().any(calculation::rules_out),
            calculation::reasons(case.id, case.tax_year, &entries_url, blockers),
            None,
            recorded,
        ),
    };
    let list = |kind, id, title| {
        let payments = calculation::payments(case.id, &current, kind);
        let count = match payments.len() {
            1 => "1 Zahlung".to_owned(),
            count => format!("{count} Zahlungen"),
        };
        let total: Eur = match kind {
            EntryKind::Receipt => totals.receipts,
            EntryKind::Expense => totals.expenses,
        };
        PaymentList {
            id,
            title,
            payments,
            count,
            total: german::format_amount(total),
        }
    };
    render(&Page {
        shell: Shell::new(Nav::Overview, &viewer, &uri).with_case(&case),
        label: case.label.as_str().to_owned(),
        year: case.tax_year,
        version: crate::VERSION,
        code: {
            let code = data_code(case.tax_year, &answers, &current);
            format!("{} {}", &code[..4], &code[4..])
        },
        overview_url: super::dashboard::url(case.id),
        calculation_url: calculation::url(case.id),
        payments_csv_url: (!counted.is_empty()).then(|| super::export::payments_url(case.id)),
        case_file_url: super::case_file::url(case.id),
        unsupported,
        reasons,
        calculated: result.is_some(),
        result,
        lists: [
            list(EntryKind::Receipt, "receipts-list", "Einnahmen"),
            list(EntryKind::Expense, "expenses-list", "Ausgaben"),
        ],
        cancelled: current
            .iter()
            .filter(|current| current.version.cancelled)
            .count(),
        answers: Question::ALL
            .into_iter()
            .map(|question| {
                let fact = answers.get(question);
                AnswerRow {
                    title: text(question).title,
                    answer: answer_label(fact),
                    state: AnswerState::of(question, fact),
                }
            })
            .collect(),
    })
}

/// A short code that changes whenever anything the summary rests on
/// changes: the year, an answer, an entry (each correction or
/// cancellation is a new version) or a rule of the year. Two printouts
/// with the same code rest on the same data.
///
/// The first 32 bits of a SHA-256 as eight hex digits, which the page
/// shows as two groups of four. It tells versions of one case apart; it
/// is no signature.
pub(super) fn data_code(year: Option<TaxYear>, answers: &Answers, current: &[Current]) -> String {
    let mut hasher = Sha256::new();
    let mut line = |text: &str| {
        hasher.update(text.as_bytes());
        hasher.update(b"\n");
    };
    line(&format!(
        "year {}",
        year.map(|year| year.to_string()).unwrap_or_default()
    ));
    if let Some(rules) = year.and_then(Rules::for_year) {
        for rule in [
            &rules.receipts_in_year,
            &rules.expenses_in_year,
            &rules.profit,
        ] {
            line(&format!("rule {} {}", rule.id, rule.version));
        }
    }
    for question in Question::ALL {
        let answer = match answers.get(question) {
            Fact::Known(true) => "yes",
            Fact::Known(false) => "no",
            Fact::Unknown => "unknown",
            Fact::Missing | Fact::NotApplicable => continue,
        };
        line(&format!("answer {} {answer}", question.key()));
    }
    let mut versions: Vec<_> = current
        .iter()
        .map(|current| (current.id.to_string(), current.version.number))
        .collect();
    versions.sort_unstable();
    for (id, number) in versions {
        line(&format!("entry {id} {number}"));
    }
    let digest = hasher.finalize();
    digest
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02X}"))
        .collect()
}

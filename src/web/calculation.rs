//! The calculation page: the EÜR profit of a case as the engine works it
//! out, with its steps, rules, sources and assumptions, or every reason
//! there is no profit yet.
//!
//! The page does no arithmetic of its own. Every amount on it comes from
//! [`eur::calculate`], formatted for German readers. The bars beside the
//! amounts are drawn to a common scale in whole cents; they only picture
//! the amounts, which stand next to them in text.

use askama::Template;
use axum::extract::{Path, State};
use axum::http::Uri;
use axum::response::Response;

use super::interview::{interview_url, question_url};
use super::interview_text::text;
use super::knowledge;
use super::{AppState, Nav, Shell, Theme, Viewer, database_error, render};
use crate::domain::eligibility::{self, Eligibility, Issue};
use crate::domain::entry::Entry;
use crate::domain::entry::EntryKind;
use crate::domain::money::Eur;
use crate::domain::period::TaxYear;
use crate::german;
use crate::persistence::cases::CaseId;
use crate::persistence::entries;
use crate::tax::eur::{self, Assumption, Blocker, Calculation, Outcome, Quantity, Rules};

pub(super) fn url(case: CaseId) -> String {
    format!("/cases/{case}/calculation")
}

/// One reason there is no profit, with where to resolve it.
pub(super) struct Reason {
    pub(super) text: String,
    pub(super) link: Option<(String, &'static str)>,
}

/// A bar picturing an amount against the largest one on the page, both
/// in whole cents. Rendered as a `meter`, so no style or script is needed.
pub(super) struct Bar {
    pub(super) value: i64,
    pub(super) max: i64,
    /// `receipts`, `expenses`, `profit` or `loss`.
    pub(super) series: &'static str,
}

/// One line of the result table.
pub(super) struct Line {
    pub(super) label: &'static str,
    /// The id of the line's step in the trace.
    pub(super) step: &'static str,
    pub(super) detail: String,
    pub(super) amount: String,
    pub(super) bar: Bar,
}

/// German month names, January first, with the abbreviations shown on
/// narrow screens.
const MONTHS: [(&str, &str); 12] = [
    ("Januar", "Jan."),
    ("Februar", "Feb."),
    ("März", "März"),
    ("April", "Apr."),
    ("Mai", "Mai"),
    ("Juni", "Juni"),
    ("Juli", "Juli"),
    ("August", "Aug."),
    ("September", "Sept."),
    ("Oktober", "Okt."),
    ("November", "Nov."),
    ("Dezember", "Dez."),
];

/// One month of the chart: what came in and what went out, `None` for
/// nothing, with bars to the scale of the largest month.
pub(super) struct Month {
    pub(super) name: &'static str,
    pub(super) short: &'static str,
    pub(super) receipts: Option<String>,
    pub(super) expenses: Option<String>,
    pub(super) receipts_bar: Bar,
    pub(super) expenses_bar: Bar,
}

/// One payment a step counted, as listed under the step.
pub(super) struct Payment {
    pub(super) date: String,
    pub(super) title: String,
    /// The document number, when there is also a description to show.
    pub(super) reference: Option<String>,
    pub(super) url: String,
    pub(super) amount: String,
}

/// One step of the trace.
pub(super) struct TraceStep {
    /// The anchor the result table links to.
    pub(super) id: &'static str,
    pub(super) title: &'static str,
    pub(super) amount: String,
    pub(super) explanation: String,
    pub(super) citation: &'static str,
    pub(super) rule_id: &'static str,
    pub(super) rule_version: u32,
    pub(super) source_title: &'static str,
    pub(super) source_url: &'static str,
    pub(super) source_publisher: &'static str,
    pub(super) retrieved: String,
    /// SHA-256 of the source text the rule rests on, as recorded.
    pub(super) snapshot_sha256: &'static str,
    /// The payments the step adds up, by payment date; empty for the
    /// profit and when there were none.
    pub(super) payments: Vec<Payment>,
    /// What opens the list: „2 Einnahmen anzeigen“.
    pub(super) payments_summary: String,
}

/// The engine's result as the calculation page and the summary show it.
pub(super) struct Breakdown {
    pub(super) lines: [Line; 2],
    pub(super) total_label: &'static str,
    pub(super) total: String,
    pub(super) total_bar: Bar,
    pub(super) trace: Vec<TraceStep>,
    /// The help articles that explain the trace's rules, each once: link
    /// and title.
    pub(super) articles: Vec<(String, &'static str)>,
    /// Receipts and expenses per month; `None` without any payment.
    pub(super) months: Option<Vec<Month>>,
    /// The year's sums, under the months.
    pub(super) receipts_total: String,
    pub(super) expenses_total: String,
    pub(super) assumptions: Vec<&'static str>,
}

#[derive(Template)]
#[template(path = "calculation.html")]
struct Page {
    shell: Shell,
    year: Option<TaxYear>,
    entries_url: String,
    summary_url: String,
    /// Some reason rules the case out, not just something still to do.
    unsupported: bool,
    reasons: Vec<Reason>,
    result: Option<Breakdown>,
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
    let eligibility = eligibility::check(case.tax_year, |q| answers.get(q));
    let outcome = outcome(case.tax_year, &eligibility, &counted);
    let entries_url = super::entries::list_url(case.id);
    let (unsupported, reasons, result) = match outcome {
        Outcome::Calculated(calculation) => (
            false,
            Vec::new(),
            Some(breakdown(case.id, &calculation, &current)),
        ),
        Outcome::Blocked(blockers) => (
            blockers.iter().any(rules_out),
            reasons(case.id, case.tax_year, &entries_url, &blockers),
            None,
        ),
    };
    render(&Page {
        shell: Shell::new(Nav::Calculation, &viewer, &uri).with_case(&case),
        year: case.tax_year,
        entries_url,
        summary_url: super::summary::url(case.id),
        unsupported,
        reasons,
        result,
    })
}

/// The engine's result for a case: its profit, or why there is none.
pub(super) fn outcome(
    year: Option<TaxYear>,
    eligibility: &Eligibility,
    counted: &[Entry],
) -> Outcome {
    match year.and_then(Rules::for_year) {
        Some(rules) => eur::calculate(rules, eligibility, counted),
        // Without rules for the year the interview reports why: the year
        // is missing or unsupported.
        None => Outcome::Blocked(
            eligibility
                .issues
                .iter()
                .copied()
                .map(Blocker::Interview)
                .collect(),
        ),
    }
}

/// Whether a blocker rules the case out, rather than being something
/// still to do.
pub(super) fn rules_out(blocker: &Blocker) -> bool {
    matches!(
        blocker,
        Blocker::Interview(Issue::YearMissing | Issue::YearUnsupported(_) | Issue::OutOfScope(_))
    )
}

pub(super) fn reasons(
    case: CaseId,
    year: Option<TaxYear>,
    entries_url: &str,
    blockers: &[Blocker],
) -> Vec<Reason> {
    let mut reasons = Vec::new();
    let unanswered = blockers
        .iter()
        .filter(|b| matches!(b, Blocker::Interview(Issue::Unanswered(_))))
        .count();
    if unanswered > 0 {
        reasons.push(Reason {
            text: if unanswered == 1 {
                "Eine Frage im Steuerinterview ist noch nicht beantwortet.".to_owned()
            } else {
                format!("{unanswered} Fragen im Steuerinterview sind noch nicht beantwortet.")
            },
            link: Some((interview_url(case), "Zum Steuerinterview")),
        });
    }
    for blocker in blockers {
        let reason = match *blocker {
            Blocker::Interview(Issue::Unanswered(_)) => continue,
            Blocker::Interview(Issue::YearMissing) => Reason {
                text: "Für diesen Steuerfall ist kein Steuerjahr gespeichert.".to_owned(),
                link: Some(("/".to_owned(), "Neuen Steuerfall in der Übersicht anlegen")),
            },
            Blocker::Interview(Issue::YearUnsupported(year)) => Reason {
                text: format!("Für das Steuerjahr {year} hat SteuerWork keine Regeln."),
                link: None,
            },
            Blocker::Interview(Issue::Unresolved(question)) => Reason {
                text: format!(
                    "„{}“ ist mit „Weiß nicht“ beantwortet und muss erst geklärt werden.",
                    text(question).title
                ),
                link: Some((question_url(case, question), "Antwort ändern")),
            },
            Blocker::Interview(Issue::OutOfScope(question)) => Reason {
                text: format!(
                    "„{}“: Diese Antwort liegt außerhalb des unterstützten Umfangs.",
                    text(question).title
                ),
                link: Some((question_url(case, question), "Antwort ansehen")),
            },
            Blocker::PaidInOtherYear { count } => Reason {
                text: format!(
                    "{} mit einem Zahlungsdatum außerhalb des Steuerjahres{}. Solche Zahlungen gehören in einen anderen Steuerfall.",
                    if count == 1 {
                        "Ein Eintrag".to_owned()
                    } else {
                        format!("{count} Einträge")
                    },
                    year.map(|year| format!(" {year}")).unwrap_or_default(),
                ),
                link: Some((entries_url.to_owned(), "Einträge ansehen")),
            },
            Blocker::TooLarge => Reason {
                text: "Die Summen sind zu groß, um sie genau zu berechnen.".to_owned(),
                link: None,
            },
        };
        reasons.push(reason);
    }
    reasons
}

fn entries_detail(count: usize, kind: &str) -> String {
    match count {
        0 => format!("keine {kind}n"),
        1 => format!("1 {kind}"),
        count => format!("{count} {kind}n"),
    }
}

/// The counted payments of one kind, as the step that adds them up lists
/// them. These are the engine's inputs for that step: it sums the
/// uncancelled entries of the kind, and calculates only when all of them
/// were paid in the tax year.
pub(super) fn payments(
    case: CaseId,
    current: &[entries::Current],
    kind: EntryKind,
) -> Vec<Payment> {
    current
        .iter()
        .filter(|current| !current.version.cancelled && current.version.entry.kind == kind)
        .map(|current| {
            let entry = &current.version.entry;
            Payment {
                date: german::format_date(entry.paid_on),
                title: super::entries::entry_title(entry),
                reference: entry
                    .description
                    .as_ref()
                    .and(entry.reference.as_ref())
                    .map(|reference| reference.as_str().to_owned()),
                url: super::entries::entry_url(case, current.id),
                amount: german::format_amount(entry.amount.get()),
            }
        })
        .collect()
}

/// The counted payments of `kind` summed per month of their payment
/// date. `None` if a sum overflows or the months don't add up to `total`,
/// the engine's sum for the kind: the chart then shows nothing rather
/// than numbers that disagree with the calculation.
fn by_month(current: &[entries::Current], kind: EntryKind, total: Eur) -> Option<[Eur; 12]> {
    let mut months = [Eur::ZERO; 12];
    for current in current {
        let entry = &current.version.entry;
        if current.version.cancelled || entry.kind != kind {
            continue;
        }
        let month = usize::try_from(entry.paid_on.month() - 1).ok()?;
        let sum = months.get_mut(month)?;
        *sum = sum.checked_add(entry.amount.get()).ok()?;
    }
    (Eur::checked_sum(months).ok()? == total).then_some(months)
}

/// The months of the year with what came in and went out, all bars to
/// one scale: the largest monthly sum of either kind.
fn months(
    current: &[entries::Current],
    receipts_total: Eur,
    expenses_total: Eur,
) -> Option<Vec<Month>> {
    if receipts_total.is_zero() && expenses_total.is_zero() {
        return None;
    }
    let receipts = by_month(current, EntryKind::Receipt, receipts_total)?;
    let expenses = by_month(current, EntryKind::Expense, expenses_total)?;
    let max = receipts
        .iter()
        .chain(&expenses)
        .map(|sum| sum.cents())
        .max()
        .unwrap_or(0)
        .max(1);
    let shown = |sum: Eur| (!sum.is_zero()).then(|| german::format_amount(sum));
    let bar = |sum: Eur, series| Bar {
        value: sum.cents(),
        max,
        series,
    };
    Some(
        MONTHS
            .iter()
            .zip(receipts.into_iter().zip(expenses))
            .map(|((name, short), (received, paid))| Month {
                name,
                short,
                receipts: shown(received),
                expenses: shown(paid),
                receipts_bar: bar(received, "receipts"),
                expenses_bar: bar(paid, "expenses"),
            })
            .collect(),
    )
}

pub(super) fn breakdown(
    case: CaseId,
    calculation: &Calculation,
    current: &[entries::Current],
) -> Breakdown {
    let year = calculation.year;
    let receipts = calculation.receipts;
    let expenses = calculation.expenses;
    // One scale for all bars: the larger sum fills its track. A profit
    // never exceeds the receipts, nor a loss the expenses.
    let max = receipts.amount.cents().max(expenses.amount.cents()).max(1);
    let bar = |amount: Eur, series| Bar {
        value: amount.cents().saturating_abs(),
        max,
        series,
    };
    let trace = calculation
        .trace
        .iter()
        .map(|step| {
            let (id, title, explanation, kind) = match step.quantity {
                Quantity::Receipts => (
                    "receipts",
                    "Betriebseinnahmen",
                    format!(
                        "Summe aller Einnahmen mit einem Zahlungsdatum im Jahr {year} ({}). Einnahmen zählen in dem Jahr, in dem sie eingegangen sind.",
                        entries_detail(receipts.count, "Einnahme")
                    ),
                    Some((EntryKind::Receipt, receipts.count, "Einnahme")),
                ),
                Quantity::Expenses => (
                    "expenses",
                    "Betriebsausgaben",
                    format!(
                        "Summe aller Ausgaben mit einem Zahlungsdatum im Jahr {year} ({}). Ausgaben zählen in dem Jahr, in dem sie bezahlt wurden.",
                        entries_detail(expenses.count, "Ausgabe")
                    ),
                    Some((EntryKind::Expense, expenses.count, "Ausgabe")),
                ),
                Quantity::Profit => (
                    "profit",
                    profit_label(step.value),
                    "Betriebseinnahmen minus Betriebsausgaben.".to_owned(),
                    None,
                ),
            };
            let (payments, payments_summary) = match kind {
                Some((kind, count, noun)) if count > 0 => (
                    payments(case, current, kind),
                    format!("{} anzeigen", entries_detail(count, noun)),
                ),
                _ => (Vec::new(), String::new()),
            };
            TraceStep {
                id,
                title,
                amount: german::format_amount(step.value),
                explanation,
                citation: step.rule.citation,
                rule_id: step.rule.id,
                rule_version: step.rule.version,
                source_title: step.rule.source.title,
                source_url: step.rule.source.url,
                source_publisher: super::publisher(step.rule.source.url)
                    .unwrap_or("externe Seite"),
                retrieved: german::format_date(step.rule.source.retrieved),
                snapshot_sha256: step.rule.source.snapshot_sha256,
                payments,
                payments_summary,
            }
        })
        .collect();
    let mut articles: Vec<(String, &'static str)> = Vec::new();
    for step in &calculation.trace {
        if let Some(article) = knowledge::article(step.rule.article) {
            let link = knowledge::url_from(article.id, None, &url(case));
            if !articles.iter().any(|(known, _)| *known == link) {
                articles.push((link, article.title()));
            }
        }
    }
    Breakdown {
        lines: [
            Line {
                label: "Betriebseinnahmen",
                step: "receipts",
                detail: entries_detail(receipts.count, "Einnahme"),
                amount: german::format_amount(receipts.amount),
                bar: bar(receipts.amount, "receipts"),
            },
            Line {
                label: "abzüglich Betriebsausgaben",
                step: "expenses",
                detail: entries_detail(expenses.count, "Ausgabe"),
                amount: german::format_amount(expenses.amount),
                bar: bar(expenses.amount, "expenses"),
            },
        ],
        total_label: profit_label(calculation.profit),
        total: german::format_amount(calculation.profit),
        total_bar: bar(
            calculation.profit,
            if calculation.profit.is_negative() {
                "loss"
            } else {
                "profit"
            },
        ),
        trace,
        articles,
        months: months(current, receipts.amount, expenses.amount),
        receipts_total: german::format_amount(receipts.amount),
        expenses_total: german::format_amount(expenses.amount),
        assumptions: calculation
            .assumptions
            .iter()
            .map(|assumption| match assumption {
                Assumption::AllPaymentsEntered => {
                    "Alle Zahlungen des Jahres sind erfasst, keine doppelt."
                }
                Assumption::OnlyBusinessPayments => {
                    "Jeder Eintrag ist eine Zahlung für die freiberufliche Tätigkeit, keine private."
                }
            })
            .collect(),
    }
}

pub(super) fn profit_label(profit: Eur) -> &'static str {
    if profit.is_negative() {
        "Verlust"
    } else {
        "Gewinn"
    }
}

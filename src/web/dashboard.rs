//! The overview of one case: where it stands, the one next step, and the
//! figures known so far.
//!
//! Everything shown comes from the stored answers and entries and from the
//! engine's result for them. The page computes no amount itself: the
//! sums are either the engine's or those of the recorded entries, and it
//! says which.

use askama::Template;
use axum::extract::{Path, State};
use axum::http::Uri;
use axum::response::Response;

use super::calculation::{self, Bar, Reason};
use super::interview::{interview_url, question_url};
use super::interview_text::text;
use super::{
    AppState, Nav, Shell, Theme, Viewer, database_error, internal_error, knowledge, render,
};
use crate::domain::eligibility::{self, Eligibility, Issue, Question};
use crate::domain::entry::{Entry, EntryKind, Totals};
use crate::domain::money::Eur;
use crate::domain::period::TaxYear;
use crate::german;
use crate::persistence::cases::{Case, CaseId};
use crate::persistence::eligibility as answers;
use crate::persistence::entries;
use crate::tax::eur::{Blocker, Outcome, Rules};

/// The overview right after the case was created, which says so.
pub(super) fn created_url(case: CaseId) -> String {
    format!("{}?created=1", url(case))
}

pub(super) fn url(case: CaseId) -> String {
    format!("/cases/{case}")
}

/// The one thing to do next, as a link with a sentence on why.
#[derive(Debug, PartialEq, Eq)]
struct Next {
    label: String,
    why: String,
    url: String,
}

/// How far a step of the case has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StepState {
    Done,
    Open,
    /// Something recorded needs a look before the case can go on.
    Check,
    /// Not possible for this case in this version.
    Blocked,
    /// Not offered by this version at all.
    Unavailable,
}

impl StepState {
    fn label(self) -> &'static str {
        match self {
            Self::Done => "Erledigt",
            Self::Open => "Offen",
            Self::Check => "Prüfen",
            Self::Blocked => "Nicht möglich",
            Self::Unavailable => "Noch nicht verfügbar",
        }
    }

    /// The status style, as in the status tag.
    fn tone(self) -> &'static str {
        match self {
            Self::Done => "success",
            Self::Open | Self::Unavailable => "neutral",
            Self::Check => "warning",
            Self::Blocked => "danger",
        }
    }
}

/// One step of the case, in the order they are done.
struct Step {
    title: &'static str,
    /// Where the step is done; `None` for a step this version lacks.
    url: Option<String>,
    detail: String,
    state: StepState,
}

/// One headline figure.
struct Metric {
    label: &'static str,
    /// `None` when it isn't known: „Nicht ermittelt“.
    amount: Option<String>,
    /// What the figure is, or why it is missing.
    note: String,
    bar: Option<Bar>,
}

#[derive(Template)]
#[template(path = "dashboard.html")]
struct Page {
    shell: Shell,
    /// The case was created just now.
    created: bool,
    label: String,
    year: Option<TaxYear>,
    /// Every reason the case is outside the supported scope; empty when
    /// it is not.
    unsupported: Vec<Reason>,
    next: Option<Next>,
    steps: Vec<Step>,
    /// Steps done, of those that can be done in this version.
    done: usize,
    doable: usize,
    answered: usize,
    questions: usize,
    metrics: [Metric; 3],
    /// The calculation's month chart, when there is one.
    months_url: Option<String>,
    summary_url: String,
    /// The article that explains the EÜR: link and title.
    article: Option<(String, &'static str)>,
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
    let answered = Question::ALL
        .into_iter()
        .filter(|question| answers.get(*question).is_answered())
        .count();
    let state = CaseState {
        case: case.id,
        eligibility: &eligibility,
        outcome: &outcome,
        answered,
        payments: counted.len(),
    };
    let steps = state.steps();
    let doable = steps
        .iter()
        .filter(|step| step.state != StepState::Unavailable)
        .count();
    let unsupported = match &outcome {
        Outcome::Blocked(blockers) if blockers.iter().any(calculation::rules_out) => {
            let entries_url = super::entries::list_url(case.id);
            calculation::reasons(case.id, case.tax_year, &entries_url, blockers)
        }
        _ => Vec::new(),
    };
    let article = case
        .tax_year
        .and_then(Rules::for_year)
        .and_then(|rules| knowledge::article(rules.profit.article))
        .map(|article| {
            (
                knowledge::url_from(article.id, None, &url(case.id)),
                article.title(),
            )
        });
    render(&Page {
        shell: Shell::new(Nav::Overview, &viewer, &uri).with_case(&case),
        created: uri.query() == Some("created=1"),
        label: case.label.as_str().to_owned(),
        year: case.tax_year,
        unsupported,
        next: state.next(),
        done: steps
            .iter()
            .filter(|step| step.state == StepState::Done)
            .count(),
        doable,
        steps,
        answered,
        questions: Question::ALL.len(),
        metrics: metrics(&outcome, &counted, recorded),
        months_url: matches!(outcome, Outcome::Calculated(_))
            .then(|| format!("{}#months-title", calculation::url(case.id))),
        summary_url: super::summary::url(case.id),
        article,
    })
}

/// Where a case stands, as the list of cases shows it: the same steps,
/// next step and result as its overview, in brief.
pub(super) struct Standing {
    pub(super) done: usize,
    pub(super) doable: usize,
    /// The next step's label and where it is done; `None` outside the
    /// supported scope.
    pub(super) next: Option<(String, String)>,
    /// The case is outside the supported scope.
    pub(super) unsupported: bool,
    /// „Gewinn“ or „Verlust“ and the amount, once calculated.
    pub(super) result: Option<(&'static str, String)>,
}

pub(super) async fn standing(state: &AppState, case: &Case) -> Result<Standing, sqlx::Error> {
    let answers = answers::answers(&state.pool, state.tenant, case.id).await?;
    let current = entries::list(&state.pool, state.tenant, case.id).await?;
    let counted = super::entries::counted(&current);
    let eligibility = eligibility::check(case.tax_year, |q| answers.get(q));
    let outcome = calculation::outcome(case.tax_year, &eligibility, &counted);
    let case_state = CaseState {
        case: case.id,
        eligibility: &eligibility,
        outcome: &outcome,
        answered: Question::ALL
            .into_iter()
            .filter(|question| answers.get(*question).is_answered())
            .count(),
        payments: counted.len(),
    };
    let steps = case_state.steps();
    Ok(Standing {
        done: steps
            .iter()
            .filter(|step| step.state == StepState::Done)
            .count(),
        doable: steps
            .iter()
            .filter(|step| step.state != StepState::Unavailable)
            .count(),
        next: case_state.next().map(|next| (next.label, next.url)),
        unsupported: case_state.rules_out(),
        result: match &outcome {
            Outcome::Calculated(calculation) if !counted.is_empty() => Some((
                calculation::profit_label(calculation.profit),
                german::format_amount(calculation.profit),
            )),
            _ => None,
        },
    })
}

/// What the next step and the steps are worked out from.
struct CaseState<'a> {
    case: CaseId,
    eligibility: &'a Eligibility,
    outcome: &'a Outcome,
    answered: usize,
    /// Uncancelled entries.
    payments: usize,
}

impl CaseState<'_> {
    fn rules_out(&self) -> bool {
        matches!(self.outcome, Outcome::Blocked(blockers) if blockers.iter().any(calculation::rules_out))
    }

    fn paid_in_other_year(&self) -> Option<usize> {
        match self.outcome {
            Outcome::Blocked(blockers) => blockers.iter().find_map(|blocker| match blocker {
                Blocker::PaidInOtherYear { count } => Some(*count),
                _ => None,
            }),
            Outcome::Calculated(_) => None,
        }
    }

    /// The one next step: the first thing that holds the case up.
    /// `None` when the case is outside the supported scope, where no step
    /// in SteuerWork helps.
    fn next(&self) -> Option<Next> {
        if self.rules_out() {
            return None;
        }
        if let Some(question) = self.eligibility.next_open() {
            let title = text(question).title;
            let url = question_url(self.case, question);
            return Some(if self.answered == 0 {
                Next {
                    label: "Steuerinterview beginnen".to_owned(),
                    why: "Einige Fragen klären, ob dieser Steuerfall in den Umfang dieser Vorschau passt.".to_owned(),
                    url,
                }
            } else if self
                .eligibility
                .issues
                .contains(&Issue::Unresolved(question))
            {
                Next {
                    label: "Ungeklärte Frage beantworten".to_owned(),
                    why: format!(
                        "„{title}“ ist mit „Weiß nicht“ beantwortet und muss noch geklärt werden."
                    ),
                    url,
                }
            } else {
                Next {
                    label: "Nächste Frage beantworten".to_owned(),
                    why: format!("Als Nächstes im Steuerinterview: „{title}“"),
                    url,
                }
            });
        }
        let entries_url = super::entries::list_url(self.case);
        if self.payments == 0 {
            return Some(Next {
                label: "Einnahmen und Ausgaben erfassen".to_owned(),
                why: "Das Steuerinterview ist abgeschlossen. Jetzt die Zahlungen des Jahres eintragen oder aus einer Tabelle übernehmen.".to_owned(),
                url: entries_url,
            });
        }
        if let Some(count) = self.paid_in_other_year() {
            return Some(Next {
                label: "Einträge prüfen".to_owned(),
                why: if count == 1 {
                    "Ein Eintrag hat ein Zahlungsdatum außerhalb des Steuerjahres.".to_owned()
                } else {
                    format!("{count} Einträge haben ein Zahlungsdatum außerhalb des Steuerjahres.")
                },
                url: entries_url,
            });
        }
        Some(Next {
            label: "Berechnung prüfen".to_owned(),
            why: "Der Gewinn ist berechnet. Rechenweg und Annahmen ansehen und prüfen, ob alle Zahlungen erfasst sind.".to_owned(),
            url: calculation::url(self.case),
        })
    }

    fn steps(&self) -> Vec<Step> {
        let total = Question::ALL.len();
        let interview = match self.eligibility.status() {
            eligibility::Status::Supported => StepState::Done,
            eligibility::Status::Unsupported => StepState::Blocked,
            eligibility::Status::Open
                if self
                    .eligibility
                    .issues
                    .iter()
                    .any(|issue| matches!(issue, Issue::Unresolved(_))) =>
            {
                StepState::Check
            }
            eligibility::Status::Open => StepState::Open,
        };
        let entries = if self.rules_out() {
            StepState::Blocked
        } else if self.paid_in_other_year().is_some() {
            StepState::Check
        } else if self.payments > 0 {
            StepState::Done
        } else {
            StepState::Open
        };
        let calculation = match self.outcome {
            Outcome::Calculated(_) if self.payments > 0 => StepState::Done,
            _ if self.rules_out() => StepState::Blocked,
            _ => StepState::Open,
        };
        vec![
            Step {
                title: "Steuerinterview",
                url: Some(interview_url(self.case)),
                detail: format!("{} von {total} Fragen beantwortet", self.answered),
                state: interview,
            },
            Step {
                title: "Einnahmen und Ausgaben",
                url: Some(super::entries::list_url(self.case)),
                detail: match self.payments {
                    0 => "Noch keine Zahlung erfasst".to_owned(),
                    1 => "1 Zahlung erfasst".to_owned(),
                    count => format!("{count} Zahlungen erfasst"),
                },
                state: entries,
            },
            Step {
                title: "Berechnung",
                url: Some(calculation::url(self.case)),
                detail: match calculation {
                    StepState::Done => "Gewinn berechnet, Vorschau".to_owned(),
                    StepState::Blocked => "Für diesen Steuerfall nicht möglich".to_owned(),
                    _ => "Noch nicht möglich".to_owned(),
                },
                state: calculation,
            },
            Step {
                title: "An das Finanzamt übermitteln",
                url: None,
                detail: "In dieser Version nicht möglich".to_owned(),
                state: StepState::Unavailable,
            },
        ]
    }
}

/// Einnahmen, Ausgaben and Gewinn: the engine's figures when it
/// calculated, otherwise the recorded sums and no profit. All bars share
/// one scale, the larger of receipts and expenses.
fn metrics(outcome: &Outcome, counted: &[Entry], recorded: Totals) -> [Metric; 3] {
    let count = |kind| counted.iter().filter(|entry| entry.kind == kind).count();
    let (receipts, expenses, profit, source) = match outcome {
        Outcome::Calculated(calculation) => (
            calculation.receipts.amount,
            calculation.expenses.amount,
            Some(calculation.profit),
            "berechnet",
        ),
        Outcome::Blocked(_) => (recorded.receipts, recorded.expenses, None, "erfasst"),
    };
    let max = receipts.cents().max(expenses.cents()).max(1);
    let bar = |amount: Eur, series| {
        Some(Bar {
            value: amount.cents().saturating_abs(),
            max,
            series,
        })
    };
    let note = |kind, one: &str, many: &str| match count(kind) {
        1 => format!("{source}, aus 1 {one}"),
        n => format!("{source}, aus {n} {many}"),
    };
    [
        Metric {
            label: "Einnahmen",
            amount: Some(german::format_amount(receipts)),
            note: note(EntryKind::Receipt, "Einnahme", "Einnahmen"),
            bar: bar(receipts, "receipts"),
        },
        Metric {
            label: "Ausgaben",
            amount: Some(german::format_amount(expenses)),
            note: note(EntryKind::Expense, "Ausgabe", "Ausgaben"),
            bar: bar(expenses, "expenses"),
        },
        match profit {
            Some(profit) => Metric {
                label: calculation::profit_label(profit),
                amount: Some(german::format_amount(profit)),
                note: "berechnet, Einnahmen minus Ausgaben".to_owned(),
                bar: bar(
                    profit,
                    if profit.is_negative() {
                        "loss"
                    } else {
                        "profit"
                    },
                ),
            },
            None => Metric {
                label: "Gewinn",
                amount: None,
                note: "erst nach der Berechnung".to_owned(),
                bar: None,
            },
        },
    ]
}

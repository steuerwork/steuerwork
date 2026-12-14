//! The eligibility interview of a case: one question per page and a
//! summary of where the case stands.
//!
//! Every state shown comes from the stored answers: a page never claims an
//! answer was saved before the database confirmed it. A question nobody has
//! answered starts with no choice selected.

use askama::Template;
use axum::Form;
use axum::extract::{Path, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::interview_text::{QuestionText, question_for_slug, text};
use super::knowledge;
use super::{
    AppState, Nav, Shell, Theme, Viewer, database_error, load_case, not_found, render,
    render_with_status,
};
use crate::domain::eligibility::{self, Issue, Question, Status};
use crate::domain::fact::Fact;
use crate::domain::period::TaxYear;
use crate::persistence::cases::{Case, CaseId};
use crate::persistence::eligibility::{self as answers, Answer, Answers, Saved};

/// The choices offered for every question, as `(form value, label)`.
const CHOICES: [(&str, &str); 3] = [("yes", "Ja"), ("no", "Nein"), ("unknown", "Weiß nicht")];

fn form_value(fact: Fact<bool>) -> &'static str {
    match fact {
        Fact::Known(true) => "yes",
        Fact::Known(false) => "no",
        Fact::Unknown => "unknown",
        Fact::Missing | Fact::NotApplicable => "",
    }
}

fn parse_form_value(value: &str) -> Option<Fact<bool>> {
    match value {
        "" => Some(Fact::Missing),
        "yes" => Some(Fact::Known(true)),
        "no" => Some(Fact::Known(false)),
        "unknown" => Some(Fact::Unknown),
        _ => None,
    }
}

pub(super) fn answer_label(fact: Fact<bool>) -> &'static str {
    match fact {
        Fact::Known(true) => "Ja",
        Fact::Known(false) => "Nein",
        Fact::Unknown => "Weiß nicht",
        Fact::Missing | Fact::NotApplicable => "Noch nicht beantwortet",
    }
}

/// How one stored answer relates to the supported scope.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AnswerState {
    Fits,
    OutOfScope,
    Unresolved,
    Unanswered,
}

impl AnswerState {
    pub(super) fn of(question: Question, fact: Fact<bool>) -> Self {
        match fact {
            Fact::Known(value) if value == question.supported_answer() => Self::Fits,
            Fact::Known(_) => Self::OutOfScope,
            Fact::Unknown | Fact::NotApplicable => Self::Unresolved,
            Fact::Missing => Self::Unanswered,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Fits => "Passt",
            Self::OutOfScope => "Nicht unterstützt",
            Self::Unresolved => "Ungeklärt",
            Self::Unanswered => "Offen",
        }
    }

    /// The status style: success, danger, warning or neutral.
    pub(super) fn tone(self) -> &'static str {
        match self {
            Self::Fits => "success",
            Self::OutOfScope => "danger",
            Self::Unresolved => "warning",
            Self::Unanswered => "neutral",
        }
    }
}

pub(super) fn interview_url(case: CaseId) -> String {
    format!("/cases/{case}/interview")
}

pub(super) fn question_url(case: CaseId, question: Question) -> String {
    format!("{}/{}", interview_url(case), text(question).slug)
}

/// Replaces `{year}` with the case's year.
fn fill(text: &str, year: TaxYear) -> String {
    text.replace("{year}", &year.to_string())
}

/// Loads a case of the tenant with its answers. Anything that doesn't
/// name such a case, including a case of another tenant, is "not found".
pub(super) async fn load(state: &AppState, case: &str) -> Result<(Case, Answers), Response> {
    let case = load_case(state, case).await?;
    match answers::answers(&state.pool, state.tenant, case.id).await {
        Ok(answers) => Ok((case, answers)),
        Err(err) => Err(database_error(&err)),
    }
}

struct SummaryRow {
    title: &'static str,
    url: String,
    answer: &'static str,
    state: AnswerState,
}

#[derive(Template)]
#[template(path = "interview.html")]
struct SummaryPage {
    shell: Shell,
    status: Status,
    year: Option<TaxYear>,
    year_issue: Option<Issue>,
    rows: Vec<SummaryRow>,
    supported_years: String,
    answered: usize,
    total: usize,
    /// Where to go on with the interview, if anything is open.
    continue_url: Option<String>,
    entries_url: String,
}

pub(super) async fn summary(
    State(state): State<AppState>,
    viewer: Viewer,
    uri: Uri,
    Path(case): Path<String>,
) -> Response {
    let (case, answers) = match load(&state, &case).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let result = eligibility::check(case.tax_year, |q| answers.get(q));
    let rows: Vec<_> = Question::ALL
        .into_iter()
        .map(|question| {
            let fact = answers.get(question);
            SummaryRow {
                title: text(question).title,
                url: question_url(case.id, question),
                answer: answer_label(fact),
                state: AnswerState::of(question, fact),
            }
        })
        .collect();
    let year_issue = result
        .issues
        .iter()
        .copied()
        .find(|issue| matches!(issue, Issue::YearMissing | Issue::YearUnsupported(_)));
    // Without a supported year, answering questions leads nowhere.
    let continue_url = match year_issue {
        Some(_) => None,
        None => result.next_open().map(|q| question_url(case.id, q)),
    };
    render(&SummaryPage {
        shell: Shell::new(Nav::Interview, &viewer, &uri).with_case(&case),
        status: result.status(),
        year: case.tax_year,
        year_issue,
        answered: rows
            .iter()
            .filter(|row| row.state != AnswerState::Unanswered)
            .count(),
        total: rows.len(),
        rows,
        supported_years: eligibility::SUPPORTED_YEARS
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(", "),
        continue_url,
        entries_url: format!("/cases/{}/entries", case.id),
    })
}

#[derive(Template)]
#[template(path = "question.html")]
struct QuestionPage {
    shell: Shell,
    text: QuestionText,
    question: String,
    hint: Option<String>,
    position: usize,
    total: usize,
    /// The stored answer, which the form sends back to detect changes
    /// made elsewhere in the meantime.
    stored: &'static str,
    stored_label: &'static str,
    state: AnswerState,
    /// No choice was made when submitting.
    choice_missing: bool,
    /// The stored answer changed while this page was open.
    conflict: bool,
    action: String,
    previous_url: Option<String>,
    next_url: Option<String>,
    summary_url: String,
    /// The help article that explains more: link and title.
    article: Option<(String, &'static str)>,
}

impl QuestionPage {
    fn new(
        shell: Shell,
        case: &Case,
        year: TaxYear,
        question: Question,
        answers: &Answers,
    ) -> Self {
        let text = text(question);
        let fact = answers.get(question);
        let position = Question::ALL
            .iter()
            .position(|&q| q == question)
            .unwrap_or(0);
        Self {
            shell,
            question: fill(text.question, year),
            hint: text.hint.map(|hint| fill(hint, year)),
            position: position + 1,
            total: Question::ALL.len(),
            stored: form_value(fact),
            stored_label: answer_label(fact),
            state: AnswerState::of(question, fact),
            choice_missing: false,
            conflict: false,
            action: question_url(case.id, question),
            previous_url: position
                .checked_sub(1)
                .and_then(|index| Question::ALL.get(index))
                .map(|&q| question_url(case.id, q)),
            next_url: question.next().map(|q| question_url(case.id, q)),
            summary_url: interview_url(case.id),
            article: text.article.and_then(|(id, section)| {
                let article = knowledge::article(id)?;
                let back = question_url(case.id, question);
                Some((
                    knowledge::url_from(id, Some(section), &back),
                    article.title(),
                ))
            }),
            text,
        }
    }

    fn has_errors(&self) -> bool {
        self.choice_missing || self.conflict
    }
}

pub(super) async fn question(
    State(state): State<AppState>,
    viewer: Viewer,
    uri: Uri,
    Path((case, slug)): Path<(String, String)>,
) -> Response {
    let (case, answers) = match load(&state, &case).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let Some(question) = question_for_slug(&slug) else {
        return not_found().await;
    };
    let Some(year) = case.tax_year else {
        return Redirect::to(&interview_url(case.id)).into_response();
    };
    let shell = Shell::new(Nav::Interview, &viewer, &uri).with_case(&case);
    render(&QuestionPage::new(shell, &case, year, question, &answers))
}

#[derive(Deserialize)]
pub(super) struct AnswerForm {
    /// Absent when no choice was selected.
    answer: Option<String>,
    /// The stored answer the page showed.
    previous: String,
}

/// Saves an answer. One that fits the scope moves on to the next open
/// question; any other returns to the same question, which then explains
/// what the answer means for the case.
pub(super) async fn answer(
    State(state): State<AppState>,
    viewer: Viewer,
    uri: Uri,
    Path((case, slug)): Path<(String, String)>,
    Form(form): Form<AnswerForm>,
) -> Response {
    let (case, answers) = match load(&state, &case).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let Some(question) = question_for_slug(&slug) else {
        return not_found().await;
    };
    let Some(year) = case.tax_year else {
        return Redirect::to(&interview_url(case.id)).into_response();
    };
    let Some(based_on) = parse_form_value(&form.previous) else {
        return (StatusCode::BAD_REQUEST, "Ungültige Anfrage.").into_response();
    };
    let chosen = match form.answer.as_deref().map(parse_form_value) {
        Some(Some(Fact::Known(true))) => Answer::Yes,
        Some(Some(Fact::Known(false))) => Answer::No,
        Some(Some(Fact::Unknown)) => Answer::Unknown,
        None | Some(Some(Fact::Missing)) => {
            let shell = Shell::new(Nav::Interview, &viewer, &uri).with_case(&case);
            let mut page = QuestionPage::new(shell, &case, year, question, &answers);
            page.choice_missing = true;
            return render_with_status(StatusCode::UNPROCESSABLE_ENTITY, &page);
        }
        Some(_) => return (StatusCode::BAD_REQUEST, "Ungültige Anfrage.").into_response(),
    };
    let saved = answers::save(
        &state.pool,
        state.tenant,
        case.id,
        question,
        based_on,
        chosen,
    )
    .await;
    match saved {
        Ok(Saved::Yes) => {}
        Ok(Saved::Conflict) => {
            // Show what is stored now, so nothing is overwritten unseen.
            let answers = match answers::answers(&state.pool, state.tenant, case.id).await {
                Ok(answers) => answers,
                Err(err) => return database_error(&err),
            };
            let shell = Shell::new(Nav::Interview, &viewer, &uri).with_case(&case);
            let mut page = QuestionPage::new(shell, &case, year, question, &answers);
            page.conflict = true;
            return render_with_status(StatusCode::CONFLICT, &page);
        }
        Err(err) => return database_error(&err),
    }
    let fits = match chosen {
        Answer::Yes => question.supported_answer(),
        Answer::No => !question.supported_answer(),
        Answer::Unknown => false,
    };
    if !fits {
        return Redirect::to(&question_url(case.id, question)).into_response();
    }
    // The next question after this one that still needs an answer.
    let next_open = Question::ALL
        .into_iter()
        .skip_while(|&q| q != question)
        .skip(1)
        .find(|&q| AnswerState::of(q, answers.get(q)) != AnswerState::Fits);
    let target = match next_open {
        Some(next) => question_url(case.id, next),
        None => interview_url(case.id),
    };
    Redirect::to(&target).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_values_round_trip() {
        for fact in [
            Fact::Missing,
            Fact::Unknown,
            Fact::Known(true),
            Fact::Known(false),
        ] {
            assert_eq!(parse_form_value(form_value(fact)), Some(fact));
        }
        assert_eq!(parse_form_value("vielleicht"), None);
    }

    #[test]
    fn every_choice_has_a_form_value() {
        for (value, _) in CHOICES {
            assert!(!matches!(
                parse_form_value(value),
                None | Some(Fact::Missing)
            ));
        }
    }
}

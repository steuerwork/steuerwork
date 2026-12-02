//! The overview with the tenant's tax cases, and creating a case.

use askama::Template;
use axum::Form;
use axum::extract::State;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::{AppState, Nav, Shell, Theme, database_error, render, render_with_status};
use crate::domain::case::{CaseLabel, CaseLabelError};
use crate::persistence::cases::{self, Case};

#[derive(Template)]
#[template(path = "overview.html")]
struct Overview {
    shell: Shell,
    cases: Vec<Case>,
    /// What was entered in the form, kept after an error.
    label: String,
    label_error: Option<&'static str>,
}

pub(super) async fn overview(State(state): State<AppState>, theme: Theme, uri: Uri) -> Response {
    match cases::list(&state.pool, state.tenant).await {
        Ok(cases) => render(&Overview {
            shell: Shell::new(Nav::Overview, theme, &uri),
            cases,
            label: String::new(),
            label_error: None,
        }),
        Err(err) => database_error(&err),
    }
}

#[derive(Deserialize)]
pub(super) struct NewCase {
    label: String,
}

/// Stores a new case and returns to the overview. Invalid input shows the
/// overview again with the error and the entered text.
pub(super) async fn create(
    State(state): State<AppState>,
    theme: Theme,
    Form(form): Form<NewCase>,
) -> Response {
    let label = match CaseLabel::parse(&form.label) {
        Ok(label) => label,
        Err(err) => {
            let cases = match cases::list(&state.pool, state.tenant).await {
                Ok(cases) => cases,
                Err(err) => return database_error(&err),
            };
            let page = Overview {
                shell: Shell::new(Nav::Overview, theme, &Uri::from_static("/")),
                cases,
                label: form.label,
                label_error: Some(message(err)),
            };
            return render_with_status(StatusCode::UNPROCESSABLE_ENTITY, &page);
        }
    };
    match cases::create(&state.pool, state.tenant, &label).await {
        // See other: reloading the overview must not post the form again.
        Ok(_) => Redirect::to("/").into_response(),
        Err(err) => database_error(&err),
    }
}

fn message(err: CaseLabelError) -> &'static str {
    match err {
        CaseLabelError::Empty => "Bezeichnung eingeben, zum Beispiel „Freiberuflich 2026“.",
        CaseLabelError::TooLong => "Bezeichnung auf höchstens 100 Zeichen kürzen.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_message_names_the_actual_limit() {
        let text = message(CaseLabelError::TooLong);
        assert!(text.contains(&format!("höchstens {} Zeichen", CaseLabel::MAX_CHARS)));
    }
}

//! The start page: how SteuerWork works, the tenant's tax cases with
//! where each stands, and creating a case.

use askama::Template;
use axum::Form;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::dashboard::{self, Standing};
use super::{Nav, Scope, Shell, Theme, Viewer, database_error, render, render_with_status};
use crate::domain::case::{CaseLabel, CaseLabelError};
use crate::domain::eligibility::SUPPORTED_YEARS;
use crate::domain::period::TaxYear;
use crate::persistence::accounts::Role;
use crate::persistence::cases::{self, Case};

#[derive(Template)]
#[template(path = "overview.html")]
struct Overview {
    shell: Shell,
    cases: Vec<CaseRow>,
    /// The account was set up just now.
    welcome: bool,
    /// The session switched to this tenant just now.
    switched: bool,
    /// The password was changed just now.
    password_changed: bool,
    /// The account may only read in this tenant: no form to create a case.
    read_only: bool,
    /// The tax years SteuerWork has rules for, as text: „2026“.
    supported_years: String,
    /// What was entered in the form, kept after an error.
    form: NewCase,
    label_error: Option<&'static str>,
    year_error: Option<&'static str>,
}

/// A case in the list, with where it stands.
struct CaseRow {
    case: Case,
    url: String,
    standing: Standing,
}

/// The cases of the tenant with where each stands, oldest first.
async fn rows(state: &Scope) -> Result<Vec<CaseRow>, sqlx::Error> {
    let mut rows = Vec::new();
    for case in cases::list(&state.pool, state.tenant).await? {
        rows.push(CaseRow {
            url: dashboard::url(case.id),
            standing: dashboard::standing(state, &case).await?,
            case,
        });
    }
    Ok(rows)
}

fn is_read_only(viewer: &Viewer) -> bool {
    viewer
        .signed_in
        .as_ref()
        .is_some_and(|signed_in| signed_in.role == Role::Viewer)
}

fn supported_years() -> String {
    SUPPORTED_YEARS
        .iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

impl Overview {
    fn has_errors(&self) -> bool {
        self.label_error.is_some() || self.year_error.is_some()
    }
}

pub(super) async fn overview(state: Scope, viewer: Viewer, uri: Uri) -> Response {
    match rows(&state).await {
        Ok(cases) => render(&Overview {
            shell: Shell::new(Nav::Overview, &viewer, &uri),
            cases,
            welcome: uri.query() == Some("welcome=1"),
            switched: uri.query() == Some("switched=1"),
            password_changed: uri.query() == Some("password_changed=1"),
            read_only: is_read_only(&viewer),
            supported_years: supported_years(),
            // The latest year with rules, which most new cases are for.
            form: NewCase {
                label: String::new(),
                year: SUPPORTED_YEARS
                    .last()
                    .map(u16::to_string)
                    .unwrap_or_default(),
            },
            label_error: None,
            year_error: None,
        }),
        Err(err) => database_error(&err),
    }
}

#[derive(Default, Deserialize)]
pub(super) struct NewCase {
    label: String,
    year: String,
}

/// Stores a new case and opens its overview, where the first step waits.
/// Invalid input shows the list again with every error and the entered
/// text.
pub(super) async fn create(state: Scope, viewer: Viewer, Form(form): Form<NewCase>) -> Response {
    let label = CaseLabel::parse(&form.label);
    let year = parse_year(&form.year);
    let (Ok(label), Ok(year)) = (&label, year) else {
        let cases = match rows(&state).await {
            Ok(cases) => cases,
            Err(err) => return database_error(&err),
        };
        let page = Overview {
            shell: Shell::new(Nav::Overview, &viewer, &Uri::from_static("/")),
            cases,
            welcome: false,
            switched: false,
            password_changed: false,
            read_only: is_read_only(&viewer),
            supported_years: supported_years(),
            label_error: label.err().map(label_message),
            year_error: year.err(),
            form,
        };
        return render_with_status(StatusCode::UNPROCESSABLE_ENTITY, &page);
    };
    match cases::create(&state.pool, state.tenant, label, year).await {
        // See other: reloading the page must not post the form again.
        Ok(id) => Redirect::to(&super::dashboard::created_url(id)).into_response(),
        Err(err) => database_error(&err),
    }
}

fn label_message(err: CaseLabelError) -> &'static str {
    match err {
        CaseLabelError::Empty => "Bezeichnung eingeben, zum Beispiel „Freiberuflich 2026“.",
        CaseLabelError::TooLong => "Bezeichnung auf höchstens 100 Zeichen kürzen.",
    }
}

/// The error for a year that isn't four digits.
pub(super) const YEAR_FORMAT: &str =
    "Steuerjahr als vierstellige Jahreszahl eingeben, zum Beispiel 2026.";

/// Any four-digit year is accepted here. Whether SteuerWork supports it
/// is a separate question, answered for the case afterwards.
fn parse_year(text: &str) -> Result<TaxYear, &'static str> {
    if text.trim().is_empty() {
        Err("Steuerjahr eingeben, zum Beispiel 2026.")
    } else {
        TaxYear::parse(text).ok_or(YEAR_FORMAT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_message_names_the_actual_limit() {
        let text = label_message(CaseLabelError::TooLong);
        assert!(text.contains(&format!("höchstens {} Zeichen", CaseLabel::MAX_CHARS)));
    }
}

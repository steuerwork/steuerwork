//! One entry: its versions, correcting it and cancelling it.
//!
//! Neither overwrites anything. A correction is stored as a new version and
//! a cancellation as a version that no longer counts; the entry page shows
//! every version. Each form carries the version it was based on, and a
//! change made elsewhere in the meantime is shown before anything is saved.

use askama::Template;
use axum::Form;
use axum::extract::{Path, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::entries::{EntryFields, FieldErrors, entry_title, kind_label, list_url};
use super::{
    AppState, Nav, Shell, Theme, Viewer, database_error, load_case, not_found, render,
    render_with_status,
};
use crate::domain::entry::{Description, Entry, Reference};
use crate::domain::period::TaxYear;
use crate::german;
use crate::persistence::cases::Case;
use crate::persistence::entries::{self, EntryId, Saved, Version};

fn entry_url(case: &Case, id: EntryId) -> String {
    format!("{}/{id}", list_url(case.id))
}

/// A case of the tenant with one of its entries and all its versions,
/// oldest first. Anything else is "not found".
async fn load(
    state: &AppState,
    case: &str,
    entry: &str,
) -> Result<(Case, EntryId, Vec<Version>), Response> {
    let case = load_case(state, case).await?;
    let Some(id) = EntryId::parse(entry) else {
        return Err(not_found().await);
    };
    match entries::history(&state.pool, state.tenant, case.id, id).await {
        Ok(Some(versions)) => Ok((case, id, versions)),
        Ok(None) => Err(not_found().await),
        Err(err) => Err(database_error(&err)),
    }
}

/// The latest version; every stored entry has at least one.
fn latest(versions: &[Version]) -> &Version {
    versions.last().expect("a stored entry has a version")
}

/// An entry's values formatted for display.
pub(super) struct Shown {
    pub(super) reference: Option<String>,
    pub(super) kind: &'static str,
    pub(super) date: String,
    pub(super) amount: String,
    pub(super) description: Option<String>,
    /// The description, or the document if there is none.
    pub(super) title: String,
}

impl Shown {
    pub(super) fn of(entry: &Entry) -> Self {
        Self {
            reference: entry
                .reference
                .as_ref()
                .map(|reference| reference.as_str().to_owned()),
            kind: kind_label(entry.kind),
            date: german::format_date(entry.paid_on),
            amount: german::format_amount(entry.amount.get()),
            description: entry
                .description
                .as_ref()
                .map(|description| description.as_str().to_owned()),
            title: entry_title(entry),
        }
    }
}

struct HistoryRow {
    number: i32,
    change: &'static str,
    shown: Shown,
}

#[derive(Template)]
#[template(path = "entry.html")]
struct EntryPage {
    shell: Shell,
    current: Shown,
    number: i32,
    cancelled: bool,
    history: Vec<HistoryRow>,
    correct_url: String,
    cancel_url: String,
    list_url: String,
}

pub(super) async fn show(
    State(state): State<AppState>,
    viewer: Viewer,
    uri: Uri,
    Path((case, entry)): Path<(String, String)>,
) -> Response {
    let (case, id, versions) = match load(&state, &case, &entry).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let current = latest(&versions);
    let url = entry_url(&case, id);
    render(&EntryPage {
        shell: Shell::new(Nav::Entries, &viewer, &uri).with_case(&case),
        current: Shown::of(&current.entry),
        number: current.number,
        cancelled: current.cancelled,
        history: versions
            .iter()
            .map(|version| HistoryRow {
                number: version.number,
                change: if version.number == 1 {
                    "Erfasst"
                } else if version.cancelled {
                    "Storniert"
                } else {
                    "Korrigiert"
                },
                shown: Shown::of(&version.entry),
            })
            .collect(),
        correct_url: format!("{url}/correct"),
        cancel_url: format!("{url}/cancel"),
        list_url: list_url(case.id),
    })
}

#[derive(Template)]
#[template(path = "entry_correct.html")]
struct CorrectPage {
    shell: Shell,
    year: TaxYear,
    action: String,
    entry_url: String,
    /// The version the form is based on.
    based_on: i32,
    form: EntryFields,
    errors: FieldErrors,
    /// Another correction was stored while this form was open; these are
    /// its values.
    changed_meanwhile: Option<Shown>,
}

impl CorrectPage {
    fn has_errors(&self) -> bool {
        self.errors.any() || self.changed_meanwhile.is_some()
    }

    fn new(shell: Shell, case: &Case, year: TaxYear, id: EntryId, current: &Version) -> Self {
        let entry_url = entry_url(case, id);
        Self {
            shell: shell.with_case(case),
            year,
            action: format!("{entry_url}/correct"),
            entry_url,
            based_on: current.number,
            form: EntryFields::of(&current.entry),
            errors: FieldErrors::default(),
            changed_meanwhile: None,
        }
    }
}

pub(super) async fn correct_form(
    State(state): State<AppState>,
    viewer: Viewer,
    uri: Uri,
    Path((case, entry)): Path<(String, String)>,
) -> Response {
    let (case, id, versions) = match load(&state, &case, &entry).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let current = latest(&versions);
    // A cancelled entry stays as it is, and so does one of a case
    // without a year, which no payment date could fit.
    let (Some(year), false) = (case.tax_year, current.cancelled) else {
        return Redirect::to(&entry_url(&case, id)).into_response();
    };
    let shell = Shell::new(Nav::Entries, &viewer, &uri);
    render(&CorrectPage::new(shell, &case, year, id, current))
}

#[derive(Deserialize)]
pub(super) struct CorrectForm {
    /// The version the form was based on.
    version: String,
    #[serde(flatten)]
    fields: EntryFields,
}

/// Stores a correction as a new version and shows the entry. Invalid
/// input, or a correction made elsewhere in the meantime, shows the form
/// again with the entered values.
pub(super) async fn correct(
    State(state): State<AppState>,
    viewer: Viewer,
    uri: Uri,
    Path((case, entry)): Path<(String, String)>,
    Form(form): Form<CorrectForm>,
) -> Response {
    let (case, id, versions) = match load(&state, &case, &entry).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let Ok(based_on) = form.version.parse::<i32>() else {
        return (StatusCode::BAD_REQUEST, "Ungültige Anfrage.").into_response();
    };
    let current = latest(&versions);
    let (Some(year), false) = (case.tax_year, current.cancelled) else {
        return Redirect::to(&entry_url(&case, id)).into_response();
    };
    let shell = Shell::new(Nav::Entries, &viewer, &uri);
    let page = CorrectPage::new(shell, &case, year, id, current);
    if based_on != current.number {
        return changed_meanwhile(page, form.fields, current);
    }
    let corrected = match form.fields.parse(year) {
        Ok(entry) => entry,
        Err(errors) => {
            let page = CorrectPage {
                form: form.fields,
                errors,
                ..page
            };
            return render_with_status(StatusCode::UNPROCESSABLE_ENTITY, &page);
        }
    };
    // Nothing changed: no new version.
    if corrected == current.entry {
        return Redirect::to(&page.entry_url).into_response();
    }
    match entries::correct(&state.pool, state.tenant, case.id, id, based_on, &corrected).await {
        Ok(Saved::Yes) => Redirect::to(&page.entry_url).into_response(),
        Ok(Saved::Conflict) => {
            // Lost a race after loading: show what is stored now.
            let versions = match entries::history(&state.pool, state.tenant, case.id, id).await {
                Ok(Some(versions)) => versions,
                Ok(None) => return not_found().await,
                Err(err) => return database_error(&err),
            };
            let current = latest(&versions);
            if current.cancelled {
                return Redirect::to(&page.entry_url).into_response();
            }
            let page = CorrectPage {
                based_on: current.number,
                ..page
            };
            changed_meanwhile(page, form.fields, current)
        }
        Err(err) => database_error(&err),
    }
}

/// The correction form with the entered values, the stored ones named
/// above it, and based on the stored version, so that sending it again
/// is a deliberate choice.
fn changed_meanwhile(page: CorrectPage, fields: EntryFields, current: &Version) -> Response {
    let page = CorrectPage {
        form: fields,
        changed_meanwhile: Some(Shown::of(&current.entry)),
        based_on: current.number,
        ..page
    };
    render_with_status(StatusCode::CONFLICT, &page)
}

#[derive(Template)]
#[template(path = "entry_cancel.html")]
struct CancelPage {
    shell: Shell,
    current: Shown,
    based_on: i32,
    action: String,
    entry_url: String,
    /// The entry changed while the confirmation was open.
    changed_meanwhile: bool,
}

pub(super) async fn cancel_form(
    State(state): State<AppState>,
    viewer: Viewer,
    uri: Uri,
    Path((case, entry)): Path<(String, String)>,
) -> Response {
    let (case, id, versions) = match load(&state, &case, &entry).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let current = latest(&versions);
    if current.cancelled {
        return Redirect::to(&entry_url(&case, id)).into_response();
    }
    render(&cancel_page(
        Shell::new(Nav::Entries, &viewer, &uri),
        &case,
        id,
        current,
    ))
}

fn cancel_page(shell: Shell, case: &Case, id: EntryId, current: &Version) -> CancelPage {
    let entry_url = entry_url(case, id);
    CancelPage {
        shell: shell.with_case(case),
        current: Shown::of(&current.entry),
        based_on: current.number,
        action: format!("{entry_url}/cancel"),
        entry_url,
        changed_meanwhile: false,
    }
}

#[derive(Deserialize)]
pub(super) struct CancelForm {
    version: String,
}

/// Cancels the entry if it is still the version the confirmation showed.
pub(super) async fn cancel(
    State(state): State<AppState>,
    viewer: Viewer,
    uri: Uri,
    Path((case, entry)): Path<(String, String)>,
    Form(form): Form<CancelForm>,
) -> Response {
    let (case, id, versions) = match load(&state, &case, &entry).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let Ok(based_on) = form.version.parse::<i32>() else {
        return (StatusCode::BAD_REQUEST, "Ungültige Anfrage.").into_response();
    };
    let current = latest(&versions);
    let url = entry_url(&case, id);
    if current.cancelled {
        return Redirect::to(&url).into_response();
    }
    let saved = if based_on == current.number {
        entries::cancel(
            &state.pool,
            state.tenant,
            case.id,
            id,
            based_on,
            &current.entry,
        )
        .await
    } else {
        Ok(Saved::Conflict)
    };
    match saved {
        Ok(Saved::Yes) => Redirect::to(&url).into_response(),
        Ok(Saved::Conflict) => {
            let versions = match entries::history(&state.pool, state.tenant, case.id, id).await {
                Ok(Some(versions)) => versions,
                Ok(None) => return not_found().await,
                Err(err) => return database_error(&err),
            };
            let current = latest(&versions);
            if current.cancelled {
                return Redirect::to(&url).into_response();
            }
            let shell = Shell::new(Nav::Entries, &viewer, &uri);
            let page = CancelPage {
                changed_meanwhile: true,
                ..cancel_page(shell, &case, id, current)
            };
            render_with_status(StatusCode::CONFLICT, &page)
        }
        Err(err) => database_error(&err),
    }
}

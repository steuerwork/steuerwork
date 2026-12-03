//! Receipts and expenses of a case: the list with its totals, the form for
//! a new entry, and the fields that the correction form shares with it.
//!
//! The list shows what the database holds, the latest version of every
//! entry. A form for a new entry carries an id handed out when it was
//! shown, so sending it twice, by a double click or a reload, stores the
//! payment once.

use askama::Template;
use axum::Form;
use axum::extract::{Path, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::{
    AppState, Nav, Shell, Theme, database_error, internal_error, render, render_with_status,
};
use crate::domain::eligibility::{self, Status};
use crate::domain::entry::{
    Description, DescriptionError, Entry, EntryKind, PaymentAmount, PaymentAmountError, Totals,
};
use crate::domain::period::TaxYear;
use crate::german::{self, AmountError, DateError};
use crate::persistence::cases::{Case, CaseId};
use crate::persistence::entries::{self, Created, EntryId};

pub(super) fn list_url(case: CaseId) -> String {
    format!("/cases/{case}/entries")
}

pub(super) fn kind_label(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Receipt => "Einnahme",
        EntryKind::Expense => "Ausgabe",
    }
}

struct Row {
    url: String,
    date: String,
    kind: &'static str,
    description: String,
    amount: String,
    /// "Korrigiert" or "Storniert", if either applies.
    state: Option<&'static str>,
    cancelled: bool,
}

#[derive(Template)]
#[template(path = "entries.html")]
struct ListPage {
    shell: Shell,
    year: Option<TaxYear>,
    /// Where the case stands in the eligibility interview.
    status: Status,
    interview_url: String,
    new_url: String,
    import_url: String,
    calculation_url: String,
    rows: Vec<Row>,
    receipts: String,
    expenses: String,
    receipt_count: usize,
    expense_count: usize,
}

pub(super) async fn list(
    State(state): State<AppState>,
    theme: Theme,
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
    let counted = counted(&current);
    let Ok(totals) = Totals::of(&counted) else {
        return internal_error();
    };
    let count = |kind| counted.iter().filter(|entry| entry.kind == kind).count();
    let rows = current
        .iter()
        .map(|current| {
            let entry = &current.version.entry;
            let cancelled = current.version.cancelled;
            Row {
                url: format!("{}/{}", list_url(case.id), current.id),
                date: german::format_date(entry.paid_on),
                kind: kind_label(entry.kind),
                description: entry.description.as_str().to_owned(),
                amount: german::format_amount(entry.amount.get()),
                state: if cancelled {
                    Some("Storniert")
                } else if current.version.number > 1 {
                    Some("Korrigiert")
                } else {
                    None
                },
                cancelled,
            }
        })
        .collect();
    render(&ListPage {
        shell: Shell::new(Nav::Entries, theme, &uri).with_case(&case),
        year: case.tax_year,
        status: eligibility::check(case.tax_year, |q| answers.get(q)).status(),
        interview_url: format!("/cases/{}/interview", case.id),
        new_url: format!("{}/new", list_url(case.id)),
        import_url: super::import::url(case.id),
        calculation_url: super::calculation::url(case.id),
        rows,
        receipts: german::format_amount(totals.receipts),
        expenses: german::format_amount(totals.expenses),
        receipt_count: count(EntryKind::Receipt),
        expense_count: count(EntryKind::Expense),
    })
}

/// The entries that count: the latest version of each, without cancelled
/// ones.
pub(super) fn counted(current: &[entries::Current]) -> Vec<Entry> {
    current
        .iter()
        .filter(|current| !current.version.cancelled)
        .map(|current| current.version.entry.clone())
        .collect()
}

/// The fields of an entry as entered, kept after an error.
#[derive(Default, Deserialize)]
pub(super) struct EntryFields {
    /// `einnahme` or `ausgabe`; absent when neither was chosen.
    pub(super) kind: Option<String>,
    pub(super) date: String,
    pub(super) amount: String,
    pub(super) description: String,
}

/// What is wrong with each field, if anything.
#[derive(Default)]
pub(super) struct FieldErrors {
    pub(super) kind: Option<&'static str>,
    pub(super) date: Option<String>,
    pub(super) amount: Option<&'static str>,
    pub(super) description: Option<&'static str>,
}

impl FieldErrors {
    pub(super) fn any(&self) -> bool {
        self.kind.is_some()
            || self.date.is_some()
            || self.amount.is_some()
            || self.description.is_some()
    }
}

impl EntryFields {
    /// The fields showing a stored entry, ready for editing.
    pub(super) fn of(entry: &Entry) -> Self {
        Self {
            kind: Some(
                match entry.kind {
                    EntryKind::Receipt => "receipt",
                    EntryKind::Expense => "expense",
                }
                .to_owned(),
            ),
            date: german::format_date(entry.paid_on),
            amount: german::amount_for_input(entry.amount.get()),
            description: entry.description.as_str().to_owned(),
        }
    }

    /// Reads the fields into an entry paid in `year`, or says what is
    /// wrong with each of them.
    pub(super) fn parse(&self, year: TaxYear) -> Result<Entry, FieldErrors> {
        let kind = match self.kind.as_deref() {
            Some("receipt") => Ok(EntryKind::Receipt),
            Some("expense") => Ok(EntryKind::Expense),
            _ => Err("Einnahme oder Ausgabe auswählen."),
        };
        let paid_on = match german::parse_date(&self.date) {
            Ok(date) if i32::from(date.year()) == i32::from(year.get()) => Ok(date),
            Ok(_) => Err(format!(
                "Ein Zahlungsdatum im Jahr {year} eingeben. Zahlungen aus anderen Jahren gehören nicht in diesen Steuerfall."
            )),
            Err(err) => Err(date_message(err).to_owned()),
        };
        let amount = german::parse_amount(&self.amount)
            .map_err(amount_message)
            .and_then(|amount| PaymentAmount::new(amount).map_err(payment_amount_message));
        let description = Description::parse(&self.description).map_err(description_message);
        match (kind, paid_on, amount, description) {
            (Ok(kind), Ok(paid_on), Ok(amount), Ok(description)) => Ok(Entry {
                kind,
                paid_on,
                amount,
                description,
            }),
            (kind, paid_on, amount, description) => Err(FieldErrors {
                kind: kind.err(),
                date: paid_on.err(),
                amount: amount.err(),
                description: description.err(),
            }),
        }
    }
}

fn date_message(err: DateError) -> &'static str {
    match err {
        DateError::Empty => "Zahlungsdatum eingeben, zum Beispiel 15.03.2026.",
        DateError::Format => {
            "Zahlungsdatum als Tag, Monat und vierstelliges Jahr eingeben, zum Beispiel 15.03.2026."
        }
        DateError::NoSuchDay => "Diesen Tag gibt es im Kalender nicht. Zahlungsdatum prüfen.",
    }
}

fn amount_message(err: AmountError) -> &'static str {
    match err {
        AmountError::Empty => "Betrag eingeben, zum Beispiel 125,50.",
        AmountError::DotAsDecimal => "Cent mit einem Komma abtrennen, zum Beispiel 12,50.",
        AmountError::Format => {
            "Betrag wie 1.234,50 eingeben: ohne Vorzeichen, Komma vor den Cent, Punkte nur zwischen Tausendern."
        }
        AmountError::TooLarge => TOO_LARGE,
    }
}

const TOO_LARGE: &str = "Einen Betrag bis höchstens 999.999.999,99 € eingeben.";

fn payment_amount_message(err: PaymentAmountError) -> &'static str {
    match err {
        PaymentAmountError::NotPositive => "Einen Betrag über 0,00 € eingeben.",
        PaymentAmountError::TooLarge => TOO_LARGE,
    }
}

fn description_message(err: DescriptionError) -> &'static str {
    match err {
        DescriptionError::Empty => {
            "Beschreibung eingeben, zum Beispiel „Rechnung 2026-014, Website Muster“."
        }
        DescriptionError::TooLong => "Beschreibung auf höchstens 300 Zeichen kürzen.",
    }
}

#[derive(Template)]
#[template(path = "entry_new.html")]
struct NewPage {
    shell: Shell,
    year: TaxYear,
    action: String,
    list_url: String,
    id: EntryId,
    form: EntryFields,
    errors: FieldErrors,
    /// An entry with this form's id was stored before, with other values.
    already_saved: bool,
}

impl NewPage {
    fn has_errors(&self) -> bool {
        self.errors.any() || self.already_saved
    }
}

pub(super) async fn new(
    State(state): State<AppState>,
    theme: Theme,
    uri: Uri,
    Path(case): Path<String>,
) -> Response {
    let case = match super::load_case(&state, &case).await {
        Ok(case) => case,
        Err(response) => return response,
    };
    let Some(year) = case.tax_year else {
        return Redirect::to(&list_url(case.id)).into_response();
    };
    let id = match entries::new_id(&state.pool).await {
        Ok(id) => id,
        Err(err) => return database_error(&err),
    };
    render(&new_page(
        Shell::new(Nav::Entries, theme, &uri),
        &case,
        year,
        id,
    ))
}

fn new_page(shell: Shell, case: &Case, year: TaxYear, id: EntryId) -> NewPage {
    NewPage {
        shell: shell.with_case(case),
        year,
        action: list_url(case.id),
        list_url: list_url(case.id),
        id,
        form: EntryFields::default(),
        errors: FieldErrors::default(),
        already_saved: false,
    }
}

#[derive(Deserialize)]
pub(super) struct NewEntryForm {
    /// The id handed out with the form.
    entry: String,
    #[serde(flatten)]
    fields: EntryFields,
}

/// Stores a new entry and returns to the list. Invalid input shows the
/// form again with every error and the entered values.
pub(super) async fn create(
    State(state): State<AppState>,
    theme: Theme,
    uri: Uri,
    Path(case): Path<String>,
    Form(form): Form<NewEntryForm>,
) -> Response {
    let case = match super::load_case(&state, &case).await {
        Ok(case) => case,
        Err(response) => return response,
    };
    let Some(year) = case.tax_year else {
        return Redirect::to(&list_url(case.id)).into_response();
    };
    let Some(id) = EntryId::parse(&form.entry) else {
        return (StatusCode::BAD_REQUEST, "Ungültige Anfrage.").into_response();
    };
    let shell = Shell::new(Nav::Entries, theme, &uri);
    let entry = match form.fields.parse(year) {
        Ok(entry) => entry,
        Err(errors) => {
            let page = NewPage {
                form: form.fields,
                errors,
                ..new_page(shell, &case, year, id)
            };
            return render_with_status(StatusCode::UNPROCESSABLE_ENTITY, &page);
        }
    };
    match entries::create(&state.pool, state.tenant, case.id, id, &entry).await {
        // See other: reloading the list must not send the form again.
        Ok(Created::Yes) => Redirect::to(&list_url(case.id)).into_response(),
        Ok(Created::AlreadyExists) => {
            // Sent twice: the stored entry is the one to keep. If it holds
            // what was sent, nothing more is to do.
            let history = entries::history(&state.pool, state.tenant, case.id, id).await;
            let first = match history {
                Ok(history) => history.and_then(|versions| versions.into_iter().next()),
                Err(err) => return database_error(&err),
            };
            if first.is_some_and(|first| first.entry == entry) {
                return Redirect::to(&list_url(case.id)).into_response();
            }
            let page = NewPage {
                form: form.fields,
                already_saved: true,
                ..new_page(shell, &case, year, id)
            };
            render_with_status(StatusCode::CONFLICT, &page)
        }
        Err(err) => database_error(&err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::money::Eur;

    fn fields(kind: Option<&str>, date: &str, amount: &str, description: &str) -> EntryFields {
        EntryFields {
            kind: kind.map(str::to_owned),
            date: date.to_owned(),
            amount: amount.to_owned(),
            description: description.to_owned(),
        }
    }

    fn year() -> TaxYear {
        TaxYear::new(2026).unwrap()
    }

    #[test]
    fn reads_a_complete_entry() {
        let entry = fields(Some("expense"), "01.02.2026", "1.234,50", " Laptop-Tasche ")
            .parse(year())
            .ok()
            .unwrap();
        assert_eq!(entry.kind, EntryKind::Expense);
        assert_eq!(entry.paid_on, jiff::civil::Date::constant(2026, 2, 1));
        assert_eq!(entry.amount.get(), Eur::from_cents(123_450));
        assert_eq!(entry.description.as_str(), "Laptop-Tasche");
    }

    #[test]
    fn reports_every_field_at_once() {
        let Err(errors) = fields(None, "", "", "").parse(year()) else {
            panic!("accepted empty fields");
        };
        assert!(errors.kind.is_some());
        assert!(errors.date.is_some());
        assert!(errors.amount.is_some());
        assert!(errors.description.is_some());
    }

    #[test]
    fn refuses_a_payment_from_another_year() {
        for date in ["31.12.2025", "01.01.2027"] {
            let Err(errors) = fields(Some("receipt"), date, "10", "x").parse(year()) else {
                panic!("accepted {date}");
            };
            assert!(errors.date.unwrap().contains("im Jahr 2026"));
        }
    }

    #[test]
    fn refuses_zero_and_unknown_kinds() {
        let Err(errors) = fields(Some("receipt"), "01.02.2026", "0,00", "x").parse(year()) else {
            panic!("accepted zero");
        };
        assert_eq!(errors.amount, Some("Einen Betrag über 0,00 € eingeben."));
        let Err(errors) = fields(Some("erstattung"), "01.02.2026", "1", "x").parse(year()) else {
            panic!("accepted an unknown kind");
        };
        assert!(errors.kind.is_some());
    }

    #[test]
    fn limit_messages_name_the_actual_limits() {
        assert!(
            TOO_LARGE.contains(&german::format_amount(PaymentAmount::MAX).replace('\u{a0}', " "))
        );
        let text = description_message(DescriptionError::TooLong);
        assert!(text.contains(&format!("höchstens {} Zeichen", Description::MAX_CHARS)));
    }
}

//! Receipts and expenses of a case: the list with its totals, the table
//! for new payments (see [`super::entry_table`]), and the fields that the
//! correction form shares with it.
//!
//! The list shows what the database holds, the latest version of every
//! entry.

use askama::Template;
use axum::Form;
use axum::extract::{Path, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::columns::EntryColumns;
use super::entry_table::{self, Action, Checked, EntryTable};
use super::{AppState, Nav, Shell, Theme, database_error, internal_error, render_with_status};
use crate::domain::eligibility::{self, Status};
use crate::domain::entry::{
    Description, DescriptionError, Entry, EntryKind, PaymentAmount, PaymentAmountError, Reference,
    ReferenceError, Totals,
};
use crate::domain::period::TaxYear;
use crate::german::{self, AmountError, DateError};
use crate::persistence::cases::{Case, CaseId};
use crate::persistence::eligibility::Answers;
use crate::persistence::entries::{self, CreatedAll};

pub(super) fn list_url(case: CaseId) -> String {
    format!("/cases/{case}/entries")
}

/// What an entry is called in lists and headings: its description, or
/// the document it names.
pub(super) fn entry_title(entry: &Entry) -> String {
    match (&entry.description, &entry.reference) {
        (Some(description), _) => description.as_str().to_owned(),
        (None, Some(reference)) => format!("Beleg {}", reference.as_str()),
        // The database refuses such an entry.
        (None, None) => "Ohne Beschreibung".to_owned(),
    }
}

pub(super) fn kind_label(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Receipt => "Einnahme",
        EntryKind::Expense => "Ausgabe",
    }
}

struct Row {
    url: String,
    reference: String,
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
    list_url: String,
    import_url: String,
    calculation_url: String,
    rows: Vec<Row>,
    receipts: String,
    expenses: String,
    receipt_count: usize,
    expense_count: usize,
    /// The table for new payments, if the case has a tax year.
    table: Option<EntryTable>,
    /// Payments just stored from the table.
    saved: Option<usize>,
}

impl ListPage {
    fn has_errors(&self) -> bool {
        self.table.as_ref().is_some_and(EntryTable::has_errors)
    }
}

pub(super) async fn list(
    State(state): State<AppState>,
    theme: Theme,
    columns: EntryColumns,
    uri: Uri,
    Path(case): Path<String>,
) -> Response {
    let (case, answers) = match super::interview::load(&state, &case).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let table = match case.tax_year {
        Some(_) => match entries::new_ids(&state.pool, entry_table::EMPTY_ROWS).await {
            Ok(ids) => Some(EntryTable {
                columns,
                ..EntryTable::empty(&ids)
            }),
            Err(err) => return database_error(&err),
        },
        None => None,
    };
    // Set by the redirect after storing; only a count, so harmless.
    let saved = uri.query().and_then(|query| {
        query
            .split('&')
            .find_map(|pair| pair.strip_prefix("saved="))
            .and_then(|count| count.parse().ok())
    });
    let shell = Shell::new(Nav::Entries, theme, &uri);
    list_page(&state, shell, &case, &answers, table, saved, StatusCode::OK).await
}

/// The entries page with `table` below the list.
async fn list_page(
    state: &AppState,
    shell: Shell,
    case: &Case,
    answers: &Answers,
    table: Option<EntryTable>,
    saved: Option<usize>,
    status: StatusCode,
) -> Response {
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
                reference: entry
                    .reference
                    .as_ref()
                    .map_or_else(String::new, |reference| reference.as_str().to_owned()),
                date: german::format_date(entry.paid_on),
                kind: kind_label(entry.kind),
                description: entry_title(entry),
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
    render_with_status(
        status,
        &ListPage {
            shell: shell.with_case(case),
            year: case.tax_year,
            status: eligibility::check(case.tax_year, |q| answers.get(q)).status(),
            interview_url: format!("/cases/{}/interview", case.id),
            list_url: list_url(case.id),
            import_url: super::import::url(case.id),
            calculation_url: super::calculation::url(case.id),
            rows,
            receipts: german::format_amount(totals.receipts),
            expenses: german::format_amount(totals.expenses),
            receipt_count: count(EntryKind::Receipt),
            expense_count: count(EntryKind::Expense),
            table,
            saved,
        },
    )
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
    /// The document reference; empty when there is none.
    #[serde(default)]
    pub(super) reference: String,
    /// `einnahme` or `ausgabe`; absent when neither was chosen.
    pub(super) kind: Option<String>,
    pub(super) date: String,
    pub(super) amount: String,
    pub(super) description: String,
}

/// What is wrong with each field, if anything.
#[derive(Default)]
pub(super) struct FieldErrors {
    pub(super) reference: Option<&'static str>,
    pub(super) kind: Option<&'static str>,
    pub(super) date: Option<String>,
    pub(super) amount: Option<&'static str>,
    pub(super) description: Option<&'static str>,
}

impl FieldErrors {
    pub(super) fn any(&self) -> bool {
        self.reference.is_some()
            || self.kind.is_some()
            || self.date.is_some()
            || self.amount.is_some()
            || self.description.is_some()
    }
}

impl EntryFields {
    /// The fields showing a stored entry, ready for editing.
    pub(super) fn of(entry: &Entry) -> Self {
        Self {
            reference: entry
                .reference
                .as_ref()
                .map_or_else(String::new, |reference| reference.as_str().to_owned()),
            kind: Some(
                match entry.kind {
                    EntryKind::Receipt => "receipt",
                    EntryKind::Expense => "expense",
                }
                .to_owned(),
            ),
            date: german::format_date(entry.paid_on),
            amount: german::amount_for_input(entry.amount.get()),
            description: entry
                .description
                .as_ref()
                .map_or_else(String::new, |description| description.as_str().to_owned()),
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
        let amount = german::parse_typed_amount(&self.amount)
            .map_err(amount_message)
            .and_then(|amount| PaymentAmount::new(amount).map_err(payment_amount_message));
        let reference = Reference::parse_optional(&self.reference).map_err(reference_message);
        // A named document says what the payment was for, so then the
        // description may be left out; a reference with an error doesn't
        // need a second message here.
        let description = match Description::parse(&self.description) {
            Ok(description) => Ok(Some(description)),
            Err(DescriptionError::Empty) if !self.reference.trim().is_empty() => Ok(None),
            Err(err) => Err(description_message(err)),
        };
        match (reference, kind, paid_on, amount, description) {
            (Ok(reference), Ok(kind), Ok(paid_on), Ok(amount), Ok(description)) => Ok(Entry {
                reference,
                kind,
                paid_on,
                amount,
                description,
            }),
            (reference, kind, paid_on, amount, description) => Err(FieldErrors {
                reference: reference.err(),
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

pub(super) const TOO_LARGE: &str = "Einen Betrag bis höchstens 999.999.999,99 € eingeben.";

fn payment_amount_message(err: PaymentAmountError) -> &'static str {
    match err {
        PaymentAmountError::NotPositive => "Einen Betrag über 0,00 € eingeben.",
        PaymentAmountError::TooLarge => TOO_LARGE,
    }
}

fn reference_message(err: ReferenceError) -> &'static str {
    match err {
        ReferenceError::TooLong => "Beleg-Nr. auf höchstens 50 Zeichen kürzen.",
        ReferenceError::Control => "Beleg-Nr. ohne Tabulator oder Zeilenumbruch eingeben.",
    }
}

fn description_message(err: DescriptionError) -> &'static str {
    match err {
        DescriptionError::Empty => {
            "Beschreibung oder Beleg-Nr. eingeben, damit sich die Zahlung zuordnen lässt."
        }
        DescriptionError::TooLong => "Beschreibung auf höchstens 300 Zeichen kürzen.",
    }
}

/// Stores the filled rows of the table for new payments and returns to
/// the list, or shows the table again with what is wrong, with more rows,
/// or with completed dates to check.
pub(super) async fn create(
    State(state): State<AppState>,
    theme: Theme,
    columns: EntryColumns,
    uri: Uri,
    Path(case): Path<String>,
    Form(pairs): Form<Vec<(String, String)>>,
) -> Response {
    let (case, answers) = match super::interview::load(&state, &case).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let Some(year) = case.tax_year else {
        return Redirect::to(&list_url(case.id)).into_response();
    };
    let Some((mut table, action)) = entry_table::read(&pairs) else {
        return (StatusCode::BAD_REQUEST, "Ungültige Anfrage.").into_response();
    };
    table.columns = columns;
    let shell = Shell::new(Nav::Entries, theme, &uri);
    if action == Action::MoreRows {
        if table.can_grow() {
            match entries::new_ids(&state.pool, entry_table::EMPTY_ROWS).await {
                Ok(ids) => table.add_rows(&ids),
                Err(err) => return database_error(&err),
            }
        }
        return list_page(
            &state,
            shell,
            &case,
            &answers,
            Some(table),
            None,
            StatusCode::OK,
        )
        .await;
    }
    let ready = match entry_table::check(&mut table, year) {
        Checked::Ready(ready) => ready,
        Checked::NotYet => {
            let status = if table.has_errors() {
                StatusCode::UNPROCESSABLE_ENTITY
            } else {
                StatusCode::OK
            };
            return list_page(&state, shell, &case, &answers, Some(table), None, status).await;
        }
    };
    match entries::create_all(&state.pool, state.tenant, case.id, &ready).await {
        // See other: reloading the list must not send the table again.
        Ok(CreatedAll::Yes(count)) => {
            Redirect::to(&format!("{}?saved={count}", list_url(case.id))).into_response()
        }
        Ok(CreatedAll::AlreadyStored) => {
            Redirect::to(&format!("{}?saved={}", list_url(case.id), ready.len())).into_response()
        }
        Ok(CreatedAll::Conflict) => {
            table.conflict = true;
            list_page(
                &state,
                shell,
                &case,
                &answers,
                Some(table),
                None,
                StatusCode::CONFLICT,
            )
            .await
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
            reference: String::new(),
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
        assert_eq!(entry.description.unwrap().as_str(), "Laptop-Tasche");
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
    fn a_reference_stands_in_for_the_description() {
        let mut with_reference = fields(Some("expense"), "01.02.2026", "5", " ");
        with_reference.reference = "RE-7".to_owned();
        let entry = with_reference.parse(year()).ok().unwrap();
        assert_eq!(entry.description, None);
        assert!(entry.is_traceable());

        let Err(errors) = fields(Some("expense"), "01.02.2026", "5", "").parse(year()) else {
            panic!("accepted a payment with neither");
        };
        assert_eq!(
            errors.description,
            Some("Beschreibung oder Beleg-Nr. eingeben, damit sich die Zahlung zuordnen lässt.")
        );

        // A wrong reference gets its own message, not a second one.
        let mut wrong = fields(Some("expense"), "01.02.2026", "5", "");
        wrong.reference = "x".repeat(51);
        let Err(errors) = wrong.parse(year()) else {
            panic!("accepted a too long reference");
        };
        assert!(errors.reference.is_some());
        assert_eq!(errors.description, None);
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
        let text = reference_message(ReferenceError::TooLong);
        assert!(text.contains(&format!("höchstens {} Zeichen", Reference::MAX_CHARS)));
        let text = description_message(DescriptionError::TooLong);
        assert!(text.contains(&format!("höchstens {} Zeichen", Description::MAX_CHARS)));
    }
}

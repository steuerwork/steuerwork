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
use super::{
    AppState, Nav, Shell, Theme, Viewer, database_error, internal_error, render_with_status,
};
use crate::domain::eligibility::{self, Status};
use crate::domain::entry::{
    Description, DescriptionError, Entry, EntryKind, PaymentAmount, PaymentAmountError, Reference,
    ReferenceError, Totals,
};
use crate::domain::period::TaxYear;
use crate::german::{self, AmountError, DateError};
use crate::persistence::cases::{Case, CaseId};
use crate::persistence::eligibility::Answers;
use crate::persistence::entries::{self, Change, Current, EntryId, TableSaved};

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
    receipts: String,
    expenses: String,
    receipt_count: usize,
    expense_count: usize,
    /// The table of payments, if the case has a tax year.
    table: Option<EntryTable>,
}

impl ListPage {
    fn has_errors(&self) -> bool {
        self.table.as_ref().is_some_and(EntryTable::has_errors)
    }
}

pub(super) fn entry_url(case: CaseId, entry: EntryId) -> String {
    format!("{}/{entry}", list_url(case))
}

pub(super) async fn list(
    State(state): State<AppState>,
    viewer: Viewer,
    columns: EntryColumns,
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
    let table = match case.tax_year {
        Some(_) => match entries::new_ids(&state.pool, entry_table::EMPTY_ROWS).await {
            Ok(ids) => Some(EntryTable {
                columns,
                // Set by the redirect after storing; only counts.
                saved: saved_message(uri.query().unwrap_or_default()),
                ..EntryTable::of(&current, |id| entry_url(case.id, id), &ids)
            }),
            Err(err) => return database_error(&err),
        },
        None => None,
    };
    let shell = Shell::new(Nav::Entries, &viewer, &uri);
    list_page(shell, &case, &answers, &current, table, StatusCode::OK)
}

/// "2 neue Zahlungen und 1 Korrektur gespeichert" from the counts the
/// redirect after storing carries.
fn saved_message(query: &str) -> Option<String> {
    let count = |name: &str| -> usize {
        query
            .split('&')
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('='))
            .and_then(|count| count.parse().ok())
            .unwrap_or(0)
    };
    let parts: Vec<String> = [
        (count("saved"), "neue Zahlung", "neue Zahlungen"),
        (count("corrected"), "Korrektur", "Korrekturen"),
        (count("cancelled"), "Stornierung", "Stornierungen"),
    ]
    .into_iter()
    .filter(|(count, _, _)| *count > 0)
    .map(|(count, one, more)| format!("{count} {}", if count == 1 { one } else { more }))
    .collect();
    let (last, rest) = parts.split_last()?;
    if rest.is_empty() {
        Some(format!("{last} gespeichert"))
    } else {
        Some(format!("{} und {last} gespeichert", rest.join(", ")))
    }
}

/// The entries page with its totals and `table`.
fn list_page(
    shell: Shell,
    case: &Case,
    answers: &Answers,
    current: &[Current],
    table: Option<EntryTable>,
    status: StatusCode,
) -> Response {
    let counted = counted(current);
    let Ok(totals) = Totals::of(&counted) else {
        return internal_error();
    };
    let count = |kind| counted.iter().filter(|entry| entry.kind == kind).count();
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
            receipts: german::format_amount(totals.receipts),
            expenses: german::format_amount(totals.expenses),
            receipt_count: count(EntryKind::Receipt),
            expense_count: count(EntryKind::Expense),
            table,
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
        // Dates typed short are completed to the tax year first.
        let date = i16::try_from(year.get())
            .ok()
            .and_then(|full| german::complete_short_date(&self.date, full))
            .unwrap_or_else(|| self.date.clone());
        let paid_on = match german::parse_date(&date) {
            Ok(date) if i32::from(date.year()) == i32::from(year.get()) => Ok(date),
            Ok(_) => Err(other_year_message(year)),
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

pub(super) fn other_year_message(year: TaxYear) -> String {
    format!(
        "Ein Zahlungsdatum im Jahr {year} eingeben. Zahlungen aus anderen Jahren gehören nicht in diesen Steuerfall."
    )
}

pub(super) fn date_message(err: DateError) -> &'static str {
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

pub(super) fn reference_message(err: ReferenceError) -> &'static str {
    match err {
        ReferenceError::TooLong => "Beleg-Nr. auf höchstens 50 Zeichen kürzen.",
        ReferenceError::Control => "Beleg-Nr. ohne Tabulator oder Zeilenumbruch eingeben.",
    }
}

pub(super) fn description_message(err: DescriptionError) -> &'static str {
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
    viewer: Viewer,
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
    let Some(sent) = entry_table::read(&pairs) else {
        return bad_request();
    };
    let shell = Shell::new(Nav::Entries, &viewer, &uri);
    // At most twice: once more if a saved row changed between reading the
    // payments and storing, to show what changed.
    let mut changed_meanwhile = false;
    loop {
        let current = match entries::list(&state.pool, state.tenant, case.id).await {
            Ok(current) => current,
            Err(err) => return database_error(&err),
        };
        let Some(mut table) = sent.table(&current, |id| entry_url(case.id, id)) else {
            return bad_request();
        };
        table.columns = columns;
        table.unsaved = sent.holds_input(&current);
        if sent.action == Action::MoreRows {
            if table.can_grow() {
                match entries::new_ids(&state.pool, entry_table::EMPTY_ROWS).await {
                    Ok(ids) => table.add_rows(&ids),
                    Err(err) => return database_error(&err),
                }
            }
            return list_page(
                shell,
                &case,
                &answers,
                &current,
                Some(table),
                StatusCode::OK,
            );
        }
        let (new, changes) = match entry_table::check(&mut table, year, &current) {
            Checked::Ready { new, changes } if !changed_meanwhile => (new, changes),
            Checked::Ready { .. } | Checked::NotYet => {
                let status = if changed_meanwhile {
                    StatusCode::CONFLICT
                } else if table.has_errors() {
                    StatusCode::UNPROCESSABLE_ENTITY
                } else {
                    StatusCode::OK
                };
                return list_page(shell, &case, &answers, &current, Some(table), status);
            }
        };
        match entries::save_table(&state.pool, state.tenant, case.id, &new, &changes).await {
            Ok(TableSaved::Yes) => {
                let corrected = changes
                    .iter()
                    .filter(|change| matches!(change, Change::Correct { .. }))
                    .count();
                // See other: reloading the list must not send the table again.
                return Redirect::to(&format!(
                    "{}?saved={}&corrected={corrected}&cancelled={}",
                    list_url(case.id),
                    new.len(),
                    changes.len() - corrected
                ))
                .into_response();
            }
            Ok(TableSaved::Taken) => {
                table.conflict = true;
                return list_page(
                    shell,
                    &case,
                    &answers,
                    &current,
                    Some(table),
                    StatusCode::CONFLICT,
                );
            }
            Ok(TableSaved::Changed(_)) if !changed_meanwhile => changed_meanwhile = true,
            Ok(TableSaved::Changed(_)) => {
                return list_page(
                    shell,
                    &case,
                    &answers,
                    &current,
                    Some(table),
                    StatusCode::CONFLICT,
                );
            }
            Err(err) => return database_error(&err),
        }
    }
}

fn bad_request() -> Response {
    (StatusCode::BAD_REQUEST, "Ungültige Anfrage.").into_response()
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

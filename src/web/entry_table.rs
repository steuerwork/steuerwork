//! The entry table on the entries page: every payment of the case as a
//! row, followed by empty rows for new ones, one native control per cell,
//! so it works without JavaScript.
//!
//! The sign of the amount tells receipts from expenses, as on a bank
//! statement: `1.200,00` came in, `-49,90` went out; the sign shows it,
//! so no label repeats it. Saved rows can be changed in place, each change
//! a new version of its payment, or cancelled with their Storno box;
//! cancelled payments stay as read-only rows. Saving checks every filled
//! or changed row and stores all of it in one transaction, or nothing: a
//! row with an error keeps the whole table, with every value, on the page.
//!
//! Every row carries its entry id, handed out with the table for new rows,
//! and saved rows the version the table showed. So sending the same table
//! twice stores it once, and a payment changed elsewhere meanwhile is never
//! overwritten. Empty new rows are left out. A date typed short is
//! completed to the tax year and stored completed, in one step.

use std::collections::{HashMap, HashSet};

use super::columns::{self, EntryColumns};
use super::entries::{self, EntryFields, TOO_LARGE};
use crate::domain::entry::{DescriptionError, Entry, EntryKind, ReferenceError};
use crate::domain::money::Eur;
use crate::domain::period::TaxYear;
use crate::german::{self, AmountError, DateError};
use crate::persistence::entries::{Change, Current, EntryId};

/// Empty rows in a fresh table, and added by "Weitere Zeilen".
pub(super) const EMPTY_ROWS: usize = 5;

/// The most rows a table may have, which bounds a request. Saved
/// payments count too.
pub(super) const MAX_ROWS: usize = 2_000;

/// What the user asked for with the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Save,
    MoreRows,
}

/// What a row stands for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum RowState {
    /// A row for a new payment.
    #[default]
    New,
    /// A saved payment, as of this version.
    Saved { version: i32 },
    /// A cancelled payment, shown but not editable.
    Cancelled,
}

/// One row as shown, with its values as typed (or completed) and what is
/// wrong with each cell.
#[derive(Clone, Debug, Default)]
pub(super) struct TableRow {
    pub(super) number: usize,
    pub(super) id: String,
    pub(super) state: RowState,
    /// The page with the payment's history, for saved and cancelled rows.
    pub(super) url: Option<String>,
    pub(super) reference: String,
    pub(super) date: String,
    pub(super) amount: String,
    pub(super) description: String,
    /// The Storno box is ticked.
    pub(super) cancel: bool,
    /// The version the table showed, for saved and cancelled rows as
    /// sent back.
    shown_version: Option<i32>,
    /// What is wrong with the row as a whole.
    pub(super) row_error: Option<String>,
    pub(super) reference_error: Option<&'static str>,
    pub(super) date_error: Option<String>,
    pub(super) amount_error: Option<&'static str>,
    pub(super) description_error: Option<&'static str>,
}

impl TableRow {
    fn is_empty(&self) -> bool {
        [&self.reference, &self.date, &self.amount, &self.description]
            .iter()
            .all(|cell| cell.trim().is_empty())
    }

    pub(super) fn is_new(&self) -> bool {
        self.state == RowState::New
    }

    pub(super) fn is_saved(&self) -> bool {
        matches!(self.state, RowState::Saved { .. })
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.state == RowState::Cancelled
    }

    /// The version to send back, empty for rows that have none.
    pub(super) fn version(&self) -> String {
        match self.state {
            RowState::Saved { version } => version.to_string(),
            RowState::New | RowState::Cancelled => String::new(),
        }
    }

    /// The values of a stored entry, as the table shows them.
    fn show(&mut self, entry: &Entry) {
        self.reference = entry
            .reference
            .as_ref()
            .map_or_else(String::new, |reference| reference.as_str().to_owned());
        self.date = german::format_date(entry.paid_on);
        let amount = entry.amount.get();
        self.amount = german::amount_for_input(match entry.kind {
            EntryKind::Receipt => amount,
            EntryKind::Expense => amount.checked_neg().unwrap_or(amount),
        });
        self.description = entry
            .description
            .as_ref()
            .map_or_else(String::new, |description| description.as_str().to_owned());
    }

    /// The errors of this row's cells: the id of the control, the column
    /// name and the message.
    pub(super) fn errors(&self) -> Vec<(String, &'static str, String)> {
        [
            (
                "reference",
                "Beleg-Nr.",
                self.reference_error.map(str::to_owned),
            ),
            ("date", "Zahlungsdatum", self.date_error.clone()),
            ("amount", "Betrag", self.amount_error.map(str::to_owned)),
            (
                "description",
                "Beschreibung",
                self.description_error.map(str::to_owned),
            ),
        ]
        .into_iter()
        .filter_map(|(id, label, error)| {
            error.map(|error| (format!("{id}-{}", self.number), label, error))
        })
        .collect()
    }

    pub(super) fn has_errors(&self) -> bool {
        self.row_error.is_some()
            || self.reference_error.is_some()
            || self.date_error.is_some()
            || self.amount_error.is_some()
            || self.description_error.is_some()
    }
}

/// An error of one cell, as listed in the error summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CellError {
    /// The id of the cell's control.
    pub(super) target: String,
    pub(super) text: String,
}

/// The table as shown on the entries page.
#[derive(Clone, Debug, Default)]
pub(super) struct EntryTable {
    pub(super) rows: Vec<TableRow>,
    /// Saving found nothing to store.
    pub(super) nothing: bool,
    /// Some new row was stored before with other values; nothing was
    /// stored.
    pub(super) conflict: bool,
    /// How wide the columns are drawn.
    pub(super) columns: EntryColumns,
    /// What the last saving stored, as a sentence.
    pub(super) saved: Option<String>,
    /// The table came back from the server with input that isn't stored,
    /// so leaving the page would lose it.
    pub(super) unsaved: bool,
}

impl EntryTable {
    /// The saved payments of a case as rows, followed by empty rows with
    /// these ids.
    pub(super) fn of(
        current: &[Current],
        entry_url: impl Fn(EntryId) -> String,
        ids: &[EntryId],
    ) -> Self {
        let mut table = Self::default();
        for saved in current {
            let mut row = TableRow {
                number: table.rows.len() + 1,
                id: saved.id.to_string(),
                state: if saved.version.cancelled {
                    RowState::Cancelled
                } else {
                    RowState::Saved {
                        version: saved.version.number,
                    }
                },
                url: Some(entry_url(saved.id)),
                ..TableRow::default()
            };
            row.show(&saved.version.entry);
            table.rows.push(row);
        }
        table.add_rows(ids);
        table
    }

    /// Adds empty rows with these ids at the end.
    pub(super) fn add_rows(&mut self, ids: &[EntryId]) {
        for id in ids {
            self.rows.push(TableRow {
                number: self.rows.len() + 1,
                id: id.to_string(),
                ..TableRow::default()
            });
        }
    }

    /// The most rows the table may have; the script that pastes rows
    /// reads it from the table.
    pub(super) fn max_rows(&self) -> usize {
        MAX_ROWS
    }

    /// Whether "Weitere Zeilen" can add rows.
    pub(super) fn can_grow(&self) -> bool {
        self.rows.len() + EMPTY_ROWS <= MAX_ROWS
    }

    /// Whether any payment is saved yet.
    pub(super) fn has_saved(&self) -> bool {
        self.rows.iter().any(|row| !row.is_new())
    }

    /// The errors of every row and cell, row by row, for the error summary.
    pub(super) fn errors(&self) -> Vec<CellError> {
        let mut errors = Vec::new();
        for row in &self.rows {
            if let Some(error) = &row.row_error {
                errors.push(CellError {
                    target: format!("reference-{}", row.number),
                    text: format!("Zeile {}: {error}", row.number),
                });
            }
            errors.extend(
                row.errors()
                    .into_iter()
                    .map(|(target, label, error)| CellError {
                        target,
                        text: format!("Zeile {}, {label}: {error}", row.number),
                    }),
            );
        }
        errors
    }

    pub(super) fn has_errors(&self) -> bool {
        self.nothing || self.conflict || self.rows.iter().any(TableRow::has_errors)
    }

    /// The messages the script shows when a cell is left with a value
    /// that saving would refuse, by the name of the problem it finds. The
    /// server's own words, so both say the same. An empty cell has none:
    /// what is missing is said on saving.
    pub(super) fn cell_messages(&self, year: TaxYear) -> [(&'static str, String); 9] {
        [
            (
                "date-format",
                entries::date_message(DateError::Format).to_owned(),
            ),
            (
                "date-no-such-day",
                entries::date_message(DateError::NoSuchDay).to_owned(),
            ),
            ("date-other-year", entries::other_year_message(year)),
            ("amount-format", AMOUNT_FORMAT.to_owned()),
            ("amount-zero", AMOUNT_ZERO.to_owned()),
            ("amount-too-large", TOO_LARGE.to_owned()),
            (
                "reference-too-long",
                entries::reference_message(ReferenceError::TooLong).to_owned(),
            ),
            (
                "reference-control",
                entries::reference_message(ReferenceError::Control).to_owned(),
            ),
            (
                "description-too-long",
                entries::description_message(DescriptionError::TooLong).to_owned(),
            ),
        ]
    }

    /// The least width of a data column, for the script that moves the
    /// column lines.
    pub(super) fn column_min(&self) -> u16 {
        columns::MIN
    }

    /// The width of the row number column, for `<col width>`.
    pub(super) fn row_number_width(&self) -> u16 {
        columns::ROW_NUMBER
    }

    /// The width of the Storno column, for `<col width>`.
    pub(super) fn storno_width(&self) -> u16 {
        columns::STORNO
    }

    /// The widths of Beleg-Nr., Zahlungsdatum and Betrag, for
    /// `<col width>`.
    pub(super) fn column_widths(&self) -> [u16; 3] {
        self.columns.fixed
    }

    /// Beschreibung's own width, if it has been widened; otherwise it
    /// takes the rest of the content width.
    pub(super) fn description_width(&self) -> Option<u16> {
        self.columns.description
    }
}

/// The table as sent: its rows in order and the ticked Storno boxes.
#[derive(Debug)]
pub(super) struct Sent {
    rows: Vec<SentRow>,
    cancel: HashSet<EntryId>,
    pub(super) action: Action,
}

#[derive(Debug)]
struct SentRow {
    id: EntryId,
    version: Option<i32>,
    reference: String,
    date: String,
    amount: String,
    description: String,
}

/// Reads the table from the form's fields as a browser sends them: the
/// controls of every row under the same names, in row order, and one
/// `cancel` field per ticked Storno box. `None` if the fields don't make
/// whole rows with valid ids, or too many.
pub(super) fn read(pairs: &[(String, String)]) -> Option<Sent> {
    let mut columns: [Vec<&str>; 6] = Default::default();
    let mut action = Action::Save;
    let mut cancel = HashSet::new();
    for (name, value) in pairs {
        let column = match name.as_str() {
            "entry" => 0,
            "version" => 1,
            "reference" => 2,
            "date" => 3,
            "amount" => 4,
            "description" => 5,
            "cancel" => {
                cancel.insert(EntryId::parse(value)?);
                continue;
            }
            "action" => {
                if value == "more" {
                    action = Action::MoreRows;
                }
                continue;
            }
            _ => continue,
        };
        columns[column].push(value);
    }
    let count = columns[0].len();
    if count == 0 || count > MAX_ROWS || columns.iter().any(|column| column.len() != count) {
        return None;
    }
    let [ids, versions, references, dates, amounts, descriptions] = columns;
    let mut rows = Vec::with_capacity(count);
    let cells = ids
        .into_iter()
        .zip(versions)
        .zip(references)
        .zip(dates)
        .zip(amounts)
        .zip(descriptions);
    for (((((id, version), reference), date), amount), description) in cells {
        rows.push(SentRow {
            id: EntryId::parse(id)?,
            version: match version {
                "" => None,
                version => Some(version.parse().ok().filter(|&version| version >= 1)?),
            },
            reference: reference.to_owned(),
            date: date.to_owned(),
            amount: amount.to_owned(),
            description: description.to_owned(),
        });
    }
    Some(Sent {
        rows,
        cancel,
        action,
    })
}

impl Sent {
    /// The table as sent, against the payments as stored now: saved rows
    /// keep what was typed, cancelled ones show what is stored. `None` if a
    /// row claims a version for an id the case doesn't have.
    pub(super) fn table(
        &self,
        current: &[Current],
        entry_url: impl Fn(EntryId) -> String,
    ) -> Option<EntryTable> {
        let stored: HashMap<EntryId, &Current> =
            current.iter().map(|saved| (saved.id, saved)).collect();
        let mut table = EntryTable::default();
        for sent in &self.rows {
            let mut row = TableRow {
                number: table.rows.len() + 1,
                id: sent.id.to_string(),
                reference: sent.reference.clone(),
                date: sent.date.clone(),
                amount: sent.amount.clone(),
                description: sent.description.clone(),
                ..TableRow::default()
            };
            match (stored.get(&sent.id), sent.version) {
                (Some(saved), _) if saved.version.cancelled => {
                    row.state = RowState::Cancelled;
                    row.url = Some(entry_url(saved.id));
                    row.show(&saved.version.entry);
                    row.cancel = self.cancel.contains(&sent.id);
                    row.shown_version = sent.version;
                }
                (Some(saved), Some(version)) => {
                    row.state = RowState::Saved { version };
                    row.url = Some(entry_url(saved.id));
                    row.cancel = self.cancel.contains(&sent.id);
                    row.shown_version = Some(version);
                }
                (None, Some(_)) => return None,
                // A new row, or one stored by an earlier sending of this
                // table, which storing recognises.
                (Some(_) | None, None) => {}
            }
            table.rows.push(row);
        }
        Some(table)
    }
}

impl Sent {
    /// Whether the table as sent holds input that isn't stored: a filled
    /// new row, a Storno tick, or a saved row typed otherwise than it is
    /// shown when stored. Rows stored by an earlier sending of this table
    /// count as stored.
    pub(super) fn holds_input(&self, current: &[Current]) -> bool {
        let stored: HashMap<EntryId, &Current> =
            current.iter().map(|saved| (saved.id, saved)).collect();
        let cells = |row: &SentRow| {
            [&row.reference, &row.date, &row.amount, &row.description]
                .map(|cell| cell.trim().to_owned())
        };
        let ticked = self
            .cancel
            .iter()
            .any(|id| stored.get(id).is_some_and(|saved| !saved.version.cancelled));
        ticked
            || self.rows.iter().any(|sent| match stored.get(&sent.id) {
                None => cells(sent).iter().any(|cell| !cell.is_empty()),
                Some(saved) if saved.version.cancelled => false,
                Some(saved) => {
                    let mut shown = TableRow::default();
                    shown.show(&saved.version.entry);
                    cells(sent) != [shown.reference, shown.date, shown.amount, shown.description]
                }
            })
    }
}

/// What checking the table found.
#[derive(Debug)]
pub(super) enum Checked {
    /// Every filled new row and every changed saved row reads as a payment
    /// of the tax year; these are to be stored.
    Ready {
        new: Vec<(EntryId, Entry)>,
        changes: Vec<Change>,
    },
    /// Not to be stored yet: the table shows why, with every value.
    NotYet,
}

/// Checks every filled new row and every saved row of `table` for `year`
/// against the payments stored now. Completes short dates, shows readable
/// dates and amounts in their usual form, and marks every cell that is
/// wrong. A saved row changed elsewhere since the table showed it shows
/// the stored values now, with what was typed in its message.
pub(super) fn check(table: &mut EntryTable, year: TaxYear, current: &[Current]) -> Checked {
    let stored: HashMap<String, &Current> = current
        .iter()
        .map(|saved| (saved.id.to_string(), saved))
        .collect();
    let full_year = i16::try_from(year.get()).ok();
    let mut new = Vec::new();
    let mut changes = Vec::new();
    for row in &mut table.rows {
        match row.state {
            RowState::Cancelled => {
                // Cancelled by an earlier sending of this table: storing
                // recognises it and stores nothing more.
                if let (true, Some(based_on), Some(id)) =
                    (row.cancel, row.shown_version, EntryId::parse(&row.id))
                {
                    changes.push(Change::Cancel { id, based_on });
                }
                row.cancel = false;
                continue;
            }
            RowState::New if row.is_empty() => continue,
            RowState::New | RowState::Saved { .. } => {}
        }
        if let Some(completed) = full_year.and_then(|y| german::complete_short_date(&row.date, y)) {
            row.date = completed;
        }
        let parsed = read_row(row, year);
        let Some(id) = EntryId::parse(&row.id) else {
            continue;
        };
        let RowState::Saved { version } = row.state else {
            if let Some(entry) = parsed {
                new.push((id, entry));
            }
            continue;
        };
        let Some(saved) = stored.get(&row.id) else {
            continue;
        };
        let unchanged = parsed.as_ref() == Some(&saved.version.entry);
        // A Storno decided on an older version is a decision to check
        // again too.
        if version != saved.version.number && (!unchanged || row.cancel) {
            // Changed elsewhere: show what is stored, keep what was typed
            // in the message, and take the new version, so saving again
            // is a deliberate choice.
            let typed = [&row.reference, &row.date, &row.amount, &row.description]
                .iter()
                .map(|cell| cell.trim())
                .filter(|cell| !cell.is_empty())
                .collect::<Vec<_>>()
                .join(" | ");
            *row = TableRow {
                state: if saved.version.cancelled {
                    RowState::Cancelled
                } else {
                    RowState::Saved {
                        version: saved.version.number,
                    }
                },
                row_error: Some(format!(
                    "Diese Zahlung wurde inzwischen an anderer Stelle geändert, zum Beispiel in einem anderen Tab. Die Zeile zeigt jetzt die gespeicherten Angaben. Eingegeben war: {typed}."
                )),
                ..TableRow {
                    number: row.number,
                    id: row.id.clone(),
                    url: row.url.clone(),
                    ..TableRow::default()
                }
            };
            row.show(&saved.version.entry);
            continue;
        }
        if version != saved.version.number {
            // What this row asks for is stored already, by an earlier
            // sending of this table or by chance; storing recognises it.
            row.state = RowState::Saved {
                version: saved.version.number,
            };
            if let Some(entry) = parsed {
                changes.push(Change::Correct {
                    id,
                    based_on: version,
                    entry,
                });
            }
            continue;
        }
        match (parsed, row.cancel) {
            (_, true) if !unchanged => {
                row.row_error = Some(
                    "Entweder die Angaben ändern oder die Zahlung stornieren, nicht beides auf einmal."
                        .to_owned(),
                );
            }
            (_, true) => changes.push(Change::Cancel {
                id,
                based_on: saved.version.number,
            }),
            (Some(entry), false) if !unchanged => changes.push(Change::Correct {
                id,
                based_on: saved.version.number,
                entry,
            }),
            _ => {}
        }
    }
    table.nothing = new.is_empty() && changes.is_empty() && !table.has_errors();
    if table.has_errors() {
        Checked::NotYet
    } else {
        Checked::Ready { new, changes }
    }
}

/// Reads one row into a payment of `year`, or marks what is wrong. Shows
/// readable dates and amounts in their usual form either way.
fn read_row(row: &mut TableRow, year: TaxYear) -> Option<Entry> {
    if let Ok(date) = german::parse_date(&row.date) {
        row.date = german::format_date(date);
    }
    let signed = read_signed(&row.amount);
    let (kind, magnitude) = match signed {
        Ok((kind, magnitude)) => {
            row.amount = german::amount_for_input(match kind {
                EntryKind::Receipt => magnitude,
                EntryKind::Expense => magnitude.checked_neg().unwrap_or(magnitude),
            });
            (kind, german::amount_for_input(magnitude))
        }
        // Stands in until the amount is fixed; its error is shown.
        Err(_) => (EntryKind::Receipt, "1".to_owned()),
    };
    let fields = EntryFields {
        reference: row.reference.clone(),
        kind: Some(kind_code(kind).to_owned()),
        date: row.date.clone(),
        amount: magnitude,
        description: row.description.clone(),
    };
    match (fields.parse(year), signed) {
        (Ok(entry), Ok(_)) => Some(entry),
        (result, signed) => {
            let errors = result.err().unwrap_or_default();
            row.reference_error = errors.reference;
            row.date_error = errors.date;
            row.amount_error = signed.err().or(errors.amount);
            row.description_error = errors.description;
            None
        }
    }
}

fn kind_code(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Receipt => "receipt",
        EntryKind::Expense => "expense",
    }
}

pub(super) const AMOUNT_FORMAT: &str =
    "Betrag wie 1.234,50 eingeben, mit Minus davor für eine Ausgabe, zum Beispiel -49,90.";
const AMOUNT_ZERO: &str = "Ein Betrag von 0,00 € ist keine Zahlung.";

/// Reads a signed amount: without a sign or with `+` a receipt, with `-`
/// an expense. Returns the kind and the amount without its sign.
fn read_signed(text: &str) -> Result<(EntryKind, Eur), &'static str> {
    let amount = german::parse_signed_typed_amount(text).map_err(|err| match err {
        AmountError::Empty => {
            "Betrag eingeben, zum Beispiel 1.200,00 für eine Einnahme oder -49,90 für eine Ausgabe."
        }
        AmountError::DotAsDecimal | AmountError::Format => AMOUNT_FORMAT,
        AmountError::TooLarge => TOO_LARGE,
    })?;
    if amount == Eur::ZERO {
        Err(AMOUNT_ZERO)
    } else if amount.is_negative() {
        Ok((
            EntryKind::Expense,
            amount.checked_neg().map_err(|_| TOO_LARGE)?,
        ))
    } else {
        Ok((EntryKind::Receipt, amount))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::entry::{Description, PaymentAmount};
    use crate::persistence::entries::Version;

    const ID1: &str = "0195f0a0-0000-7000-8000-000000000001";
    const ID2: &str = "0195f0a0-0000-7000-8000-000000000002";

    fn pairs(fields: &[(&str, &str)]) -> Vec<(String, String)> {
        fields
            .iter()
            .map(|&(name, value)| (name.to_owned(), value.to_owned()))
            .collect()
    }

    fn row(
        id: &str,
        version: &str,
        reference: &str,
        date: &str,
        amount: &str,
        description: &str,
    ) -> Vec<(String, String)> {
        pairs(&[
            ("entry", id),
            ("version", version),
            ("reference", reference),
            ("date", date),
            ("amount", amount),
            ("description", description),
        ])
    }

    fn new(
        id: &str,
        reference: &str,
        date: &str,
        amount: &str,
        description: &str,
    ) -> Vec<(String, String)> {
        row(id, "", reference, date, amount, description)
    }

    fn year() -> TaxYear {
        TaxYear::new(2026).unwrap()
    }

    fn url(id: EntryId) -> String {
        format!("/e/{id}")
    }

    /// The table for `pairs` against `current`, checked.
    fn check_sent(pairs: &[(String, String)], current: &[Current]) -> (EntryTable, Checked) {
        let sent = read(pairs).unwrap();
        let mut table = sent.table(current, url).unwrap();
        let checked = check(&mut table, year(), current);
        (table, checked)
    }

    fn stored(id: &str, number: i32, cancelled: bool) -> Current {
        Current {
            id: EntryId::parse(id).unwrap(),
            version: Version {
                number,
                entry: Entry {
                    reference: None,
                    kind: EntryKind::Expense,
                    paid_on: jiff::civil::date(2026, 2, 1),
                    amount: PaymentAmount::new(Eur::from_cents(4_990)).unwrap(),
                    description: Some(Description::parse("Software").unwrap()),
                },
                cancelled,
            },
        }
    }

    #[test]
    fn input_not_yet_stored_is_recognised() {
        let current = [stored(ID1, 1, false)];
        let holds = |fields: Vec<(String, String)>| read(&fields).unwrap().holds_input(&current);
        let saved = |amount: &str| row(ID1, "1", "", "01.02.2026", amount, "Software");
        let blank = new(ID2, "", " ", "", "");

        assert!(
            !holds([saved("-49,90"), blank.clone()].concat()),
            "nothing typed"
        );
        assert!(
            holds([saved("-49,91"), blank.clone()].concat()),
            "a saved row changed"
        );
        assert!(
            holds([saved("-49,90"), new(ID2, "", "", "", "Porto")].concat()),
            "a new row filled"
        );
        assert!(
            holds([saved("-49,90"), blank.clone(), pairs(&[("cancel", ID1)])].concat()),
            "a Storno ticked"
        );
        // A new row stored by an earlier sending of the same table.
        let again = [row(ID1, "", "", "1.2.2026", "-49,90", "Software"), blank].concat();
        assert!(holds(again.clone()), "typed otherwise than stored");
        let same = [row(ID1, "", "", "01.02.2026", "-49,90", "Software")].concat();
        assert!(!holds(same), "as stored");
        let cancelled = [stored(ID1, 2, true)];
        let sent = read(&[saved("-1,00"), pairs(&[("cancel", ID1)])].concat()).unwrap();
        assert!(
            !sent.holds_input(&cancelled),
            "a cancelled row only shows what is stored"
        );
    }

    #[test]
    fn rows_are_read_in_order_and_must_be_whole() {
        let sent = [
            new(ID1, "RE-1", "1.2.2026", "-12,5", "Porto"),
            new(ID2, "", "", "", ""),
            pairs(&[("cancel", ID2)]),
        ]
        .concat();
        let read = read(&sent).unwrap();
        assert_eq!(read.action, Action::Save);
        assert_eq!(read.rows.len(), 2);
        assert_eq!(read.rows[0].reference, "RE-1");
        assert!(read.cancel.contains(&EntryId::parse(ID2).unwrap()));

        let mut missing = sent.clone();
        missing.retain(|(name, value)| !(name == "amount" && value.is_empty()));
        assert!(
            super::read(&missing).is_none(),
            "a row without its amount cell"
        );
        assert!(
            super::read(&new("123", "", "", "", "")).is_none(),
            "a malformed id"
        );
        assert!(
            super::read(&row(ID1, "0", "", "", "", "")).is_none(),
            "version 0"
        );
        assert!(super::read(&row(ID1, "x", "", "", "", "")).is_none());
        assert!(
            super::read(&[new(ID1, "", "", "", ""), pairs(&[("cancel", "x")])].concat()).is_none()
        );
        assert!(super::read(&[]).is_none());
        let more = [new(ID1, "", "", "", ""), pairs(&[("action", "more")])].concat();
        assert_eq!(super::read(&more).unwrap().action, Action::MoreRows);
    }

    #[test]
    fn too_many_rows_are_refused() {
        let rows: Vec<_> = (0..=MAX_ROWS)
            .flat_map(|_| new(ID1, "", "", "", ""))
            .collect();
        assert!(read(&rows).is_none());
    }

    #[test]
    fn a_version_for_an_unknown_payment_is_refused() {
        let sent = read(&row(ID1, "1", "", "01.02.2026", "-49,90", "Software")).unwrap();
        assert!(sent.table(&[], url).is_none());
    }

    #[test]
    fn the_sign_tells_receipts_from_expenses() {
        let sent = [
            new(ID1, " RE-7 ", "01.02.2026", "-12.5", " Porto "),
            new(ID2, "", "03.02.2026", "+1 200", "Honorar"),
        ]
        .concat();
        let (table, checked) = check_sent(&sent, &[]);
        let Checked::Ready { new, changes } = checked else {
            panic!("refused a valid table");
        };
        assert!(changes.is_empty());
        assert_eq!(new.len(), 2);
        assert_eq!(new[0].1.kind, EntryKind::Expense);
        assert_eq!(new[0].1.amount.get().cents(), 1_250);
        assert_eq!(new[0].1.reference.as_ref().unwrap().as_str(), "RE-7");
        assert_eq!(new[1].1.kind, EntryKind::Receipt);
        assert_eq!(new[1].1.amount.get().cents(), 120_000);
        assert_eq!(table.rows[0].amount, "-12,50");
        assert_eq!(table.rows[1].amount, "1.200,00");
    }

    /// Values typed into one cell, and the problem the script names when
    /// the cell is left, as in the browser test (tests/e2e/entries.spec.ts).
    /// The server must find the same problem, with the message the page
    /// hands the script for it, and nothing where the script finds none.
    const CELL_CHECKS: &[(&str, &str, Option<&str>)] = &[
        ("date", "31.4.", Some("date-no-such-day")),
        ("date", "29.02.2026", Some("date-no-such-day")),
        ("date", "15.13.2026", Some("date-no-such-day")),
        ("date", "0.1.", Some("date-no-such-day")),
        ("date", "15.3.2025", Some("date-other-year")),
        ("date", "1.1.27", Some("date-other-year")),
        ("date", "2025-12-31", Some("date-other-year")),
        ("date", "15.1", Some("date-format")),
        ("date", "15/03/2026", Some("date-format")),
        ("date", "2026-3-15", Some("date-format")),
        ("date", "15.3.026", Some("date-format")),
        ("date", "morgen", Some("date-format")),
        ("date", "15.3.", None),
        ("date", "15.03.26", None),
        ("date", " 2026-03-15 ", None),
        ("amount", "1,234", Some("amount-format")),
        ("amount", "12 50", Some("amount-format")),
        ("amount", "1.234.50", Some("amount-format")),
        ("amount", "--5", Some("amount-format")),
        ("amount", "- 5", None),
        ("amount", "5-", Some("amount-format")),
        ("amount", "12,", Some("amount-format")),
        ("amount", "12,50€€", None),
        ("amount", "zwölf", Some("amount-format")),
        ("amount", "0", Some("amount-zero")),
        ("amount", "-0,00", Some("amount-zero")),
        ("amount", "00000000000000000000000", Some("amount-zero")),
        ("amount", "1000000000", Some("amount-too-large")),
        ("amount", "-99999999999999999999", Some("amount-too-large")),
        ("amount", "999.999.999,99", None),
        ("amount", "0000999999999", None),
        ("amount", "-49,9", None),
        ("amount", "15.50", None),
        ("amount", "1 200,50 €", None),
        ("amount", "15,-", None),
        ("reference", "RE\u{85}1", Some("reference-control")),
        ("reference", "RE-1\u{85}", None),
        (
            "reference",
            "ÄÖÜäöüß-RE-2026-0001-xxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
            Some("reference-too-long"),
        ),
        (
            "reference",
            "ÄÖÜäöüß-RE-2026-0001-xxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
            None,
        ),
        ("description", "", None),
    ];

    #[test]
    fn the_server_finds_the_problems_the_script_names() {
        let messages = EntryTable::default().cell_messages(year());
        let message = |problem: &str| {
            messages
                .iter()
                .find(|(name, _)| *name == problem)
                .map(|(_, text)| text.clone())
                .unwrap_or_else(|| panic!("no message for {problem}"))
        };
        let long = "ä".repeat(301);
        let fine = "ä".repeat(300);
        let cases = CELL_CHECKS.iter().copied().chain([
            ("description", long.as_str(), Some("description-too-long")),
            ("description", fine.as_str(), None),
        ]);
        for (column, text, problem) in cases {
            let mut values = [
                ("reference", ""),
                ("date", "15.03.2026"),
                ("amount", "-1"),
                ("description", "Porto"),
            ];
            if column == "description" {
                values[0].1 = "RE-1";
            }
            values
                .iter_mut()
                .find(|(name, _)| *name == column)
                .unwrap()
                .1 = text;
            let [reference, date, amount, description] = values.map(|(_, value)| value);
            let (table, _) = check_sent(&new(ID1, reference, date, amount, description), &[]);
            let row = &table.rows[0];
            let found = match column {
                "reference" => row.reference_error.map(str::to_owned),
                "date" => row.date_error.clone(),
                "amount" => row.amount_error.map(str::to_owned),
                _ => row.description_error.map(str::to_owned),
            };
            assert_eq!(found, problem.map(message), "{column} {text:?}");
            let others = [
                ("reference", row.reference_error.is_some()),
                ("date", row.date_error.is_some()),
                ("amount", row.amount_error.is_some()),
                ("description", row.description_error.is_some()),
            ];
            for (name, wrong) in others {
                assert!(
                    name == column || !wrong,
                    "{column} {text:?} made {name} wrong"
                );
            }
        }
    }

    #[test]
    fn every_wrong_cell_is_marked_and_listed() {
        let sent = [
            new(ID1, &"x".repeat(51), "31.04.2026", "12,505", "x"),
            new(ID2, "", "01.01.2025", "0", ""),
        ]
        .concat();
        let (table, checked) = check_sent(&sent, &[]);
        assert!(matches!(checked, Checked::NotYet));
        let errors = table.errors();
        let targets: Vec<&str> = errors.iter().map(|error| error.target.as_str()).collect();
        assert_eq!(
            targets,
            [
                "reference-1",
                "date-1",
                "amount-1",
                "date-2",
                "amount-2",
                "description-2"
            ]
        );
        assert!(
            errors[1]
                .text
                .starts_with("Zeile 1, Zahlungsdatum: Diesen Tag gibt es")
        );
        assert_eq!(
            errors[4].text,
            "Zeile 2, Betrag: Ein Betrag von 0,00 € ist keine Zahlung."
        );
        assert!(!table.nothing);
        assert_eq!(table.rows[0].amount, "12,505");
    }

    #[test]
    fn short_dates_are_completed_and_stored_in_one_step() {
        let (table, checked) = check_sent(&new(ID1, "", "1.1.26", "100", "Honorar"), &[]);
        let Checked::Ready { new: ready, .. } = checked else {
            panic!("refused a short date");
        };
        assert_eq!(ready[0].1.paid_on, jiff::civil::date(2026, 1, 1));
        assert_eq!(table.rows[0].date, "01.01.2026");
        let (table, checked) = check_sent(&new(ID1, "", "1.1.25", "100", "Honorar"), &[]);
        assert!(matches!(checked, Checked::NotYet));
        assert!(
            table.rows[0]
                .date_error
                .as_deref()
                .unwrap()
                .contains("im Jahr 2026")
        );
    }

    #[test]
    fn a_table_with_nothing_to_store_says_so() {
        let (table, checked) = check_sent(&new(ID1, " ", "", "", ""), &[]);
        assert!(matches!(checked, Checked::NotYet));
        assert!(table.nothing);

        let saved = [stored(ID1, 1, false)];
        let unchanged = row(ID1, "1", "", "01.02.2026", "-49,90", "Software");
        let (table, checked) = check_sent(&unchanged, &saved);
        assert!(matches!(checked, Checked::NotYet));
        assert!(table.nothing, "an unchanged saved row is nothing to store");
    }

    #[test]
    fn saved_rows_are_shown_with_their_values_and_version() {
        let table = EntryTable::of(&[stored(ID1, 3, false), stored(ID2, 2, true)], url, &[]);
        assert_eq!(table.rows[0].state, RowState::Saved { version: 3 });
        assert_eq!(table.rows[0].amount, "-49,90");
        assert_eq!(table.rows[0].date, "01.02.2026");
        assert_eq!(table.rows[0].version(), "3");
        assert_eq!(table.rows[1].state, RowState::Cancelled);
        assert_eq!(table.rows[1].version(), "");
        assert!(table.rows[1].url.as_deref().unwrap().ends_with(ID2));
        assert!(table.has_saved());
    }

    #[test]
    fn a_changed_saved_row_becomes_a_correction_and_a_ticked_one_a_cancellation() {
        let saved = [stored(ID1, 1, false), stored(ID2, 1, false)];
        let sent = [
            row(ID1, "1", "RE-9", "01.02.2026", "-59,90", "Software"),
            row(ID2, "1", "", "01.02.2026", "-49,90", "Software"),
            pairs(&[("cancel", ID2)]),
        ]
        .concat();
        let (_, checked) = check_sent(&sent, &saved);
        let Checked::Ready { new, changes } = checked else {
            panic!("refused a valid table");
        };
        assert!(new.is_empty());
        assert_eq!(changes.len(), 2);
        assert!(
            matches!(&changes[0], Change::Correct { based_on: 1, entry, .. } if entry.amount.get().cents() == 5_990)
        );
        assert!(matches!(changes[1], Change::Cancel { based_on: 1, .. }));
    }

    #[test]
    fn a_row_changed_and_ticked_is_refused() {
        let saved = [stored(ID1, 1, false)];
        let sent = [
            row(ID1, "1", "", "01.02.2026", "-59,90", "Software"),
            pairs(&[("cancel", ID1)]),
        ]
        .concat();
        let (table, checked) = check_sent(&sent, &saved);
        assert!(matches!(checked, Checked::NotYet));
        assert!(
            table.errors()[0]
                .text
                .starts_with("Zeile 1: Entweder die Angaben ändern")
        );
    }

    #[test]
    fn a_row_changed_elsewhere_shows_what_is_stored_now() {
        // Shown as version 1, stored meanwhile as version 2 with 49,90.
        let saved = [stored(ID1, 2, false)];
        let sent = row(ID1, "1", "", "01.02.2026", "-10,00", "Software");
        let (table, checked) = check_sent(&sent, &saved);
        assert!(matches!(checked, Checked::NotYet));
        let row = &table.rows[0];
        assert_eq!(row.amount, "-49,90");
        assert_eq!(row.state, RowState::Saved { version: 2 });
        let error = row.row_error.as_deref().unwrap();
        assert!(error.contains("inzwischen an anderer Stelle geändert"));
        assert!(error.contains("Eingegeben war: 01.02.2026 | -10,00 | Software."));

        // Unchanged by the user, it is no conflict.
        let same = row_of(ID1, "1", "-49,90");
        let (table, _) = check_sent(&same, &saved);
        assert!(table.rows[0].row_error.is_none());
    }

    fn row_of(id: &str, version: &str, amount: &str) -> Vec<(String, String)> {
        row(id, version, "", "01.02.2026", amount, "Software")
    }

    /// The same cases as the browser test of the script that formats
    /// values on leaving a cell (tests/e2e/entries.spec.ts), so both read
    /// them alike.
    #[test]
    fn the_server_reads_values_as_the_script_formats_them() {
        let date = |text: &str| -> Option<String> {
            let completed =
                german::complete_short_date(text, 2026).unwrap_or_else(|| text.to_owned());
            german::parse_date(&completed).ok().map(german::format_date)
        };
        let dates = [
            ("15.3.", Some("15.03.2026")),
            ("5.03.", Some("05.03.2026")),
            ("1.1.26", Some("01.01.2026")),
            ("31.12.25", Some("31.12.2025")),
            ("2026-02-01", Some("01.02.2026")),
            ("29.2.", None),
            ("29.2.28", Some("29.02.2028")),
            ("31.4.", None),
            ("15.1", None),
            ("15.1.2", None),
            ("1.1.026", None),
            ("x", None),
        ];
        for (text, expected) in dates {
            assert_eq!(date(text).as_deref(), expected, "{text:?}");
        }
        let amount = |text: &str| -> Option<String> {
            let signed = german::parse_signed_typed_amount(text).ok()?;
            Some(german::amount_for_input(signed))
        };
        let amounts = [
            ("15", Some("15,00")),
            ("1234", Some("1.234,00")),
            ("1.234,5", Some("1.234,50")),
            ("15.50", Some("15,50")),
            ("0.99", Some("0,99")),
            ("1.500", Some("1.500,00")),
            ("15.505", Some("15.505,00")),
            ("1 200,50", Some("1.200,50")),
            ("1\u{a0}234\u{202f}567,89 €", Some("1.234.567,89")),
            ("15,-", Some("15,00")),
            ("1.500,--", Some("1.500,00")),
            ("-49,9", Some("-49,90")),
            ("+1 200", Some("1.200,00")),
            ("12 50", None),
            ("1 200.50", None),
            ("1.234.50", None),
            ("--5", None),
            ("-", None),
            ("1,234", None),
            ("-0", Some("0,00")),
            ("€ 12,50", Some("12,50")),
        ];
        for (text, expected) in amounts {
            assert_eq!(amount(text).as_deref(), expected, "{text:?}");
        }
        // Over the largest amount the script leaves the text as typed; the
        // server refuses it when saving.
        let (_, too_large) = read_signed("1000000000").unwrap();
        assert!(PaymentAmount::new(too_large).is_err());
    }

    #[test]
    fn rows_can_be_added_up_to_the_limit() {
        let id = EntryId::parse(ID1).unwrap();
        let mut table = EntryTable::of(&[], url, &[id; EMPTY_ROWS]);
        assert_eq!(table.rows.last().unwrap().number, EMPTY_ROWS);
        assert!(table.can_grow());
        table.add_rows(&vec![id; MAX_ROWS - EMPTY_ROWS]);
        assert!(!table.can_grow());
    }
}

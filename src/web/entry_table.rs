//! The table for new receipts and expenses on the entries page: one row
//! per payment, one native control per cell, so it works without
//! JavaScript.
//!
//! The sign of the amount tells receipts from expenses, as on a bank
//! statement: `1.200,00` came in, `-49,90` went out; the sign shows it,
//! so no label repeats it. Every row carries an
//! entry id handed out with the table, so sending the same table twice
//! stores its payments once. Saving checks every filled row and stores all
//! of them in one transaction, or none: a row with an error keeps the
//! whole table, with every value, on the page. Empty rows are left out. A
//! date written without its year is completed to the tax year and shown
//! completed before anything is stored.

use super::columns::{self, EntryColumns};
use super::entries::{EntryFields, TOO_LARGE};
use crate::domain::entry::{Entry, EntryKind};
use crate::domain::money::Eur;
use crate::domain::period::TaxYear;
use crate::german::{self, AmountError};
use crate::persistence::entries::EntryId;

/// Empty rows in a fresh table, and added by "Weitere Zeilen".
pub(super) const EMPTY_ROWS: usize = 5;

/// The most rows a table may have, which bounds a request.
pub(super) const MAX_ROWS: usize = 200;

/// What the user asked for with the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Save,
    MoreRows,
}

/// One row as shown, with its values as typed (or completed) and what is
/// wrong with each cell.
#[derive(Clone, Debug, Default)]
pub(super) struct TableRow {
    pub(super) number: usize,
    pub(super) id: String,
    pub(super) reference: String,
    pub(super) date: String,
    pub(super) amount: String,
    pub(super) description: String,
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
        self.reference_error.is_some()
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
    /// Dates were completed; nothing is stored until the table is saved
    /// again.
    pub(super) completed: bool,
    /// Saving found no filled row.
    pub(super) nothing: bool,
    /// Some row was stored before with other values; nothing was stored.
    pub(super) conflict: bool,
    /// How wide the columns are drawn.
    pub(super) columns: EntryColumns,
}

impl EntryTable {
    /// A table of empty rows with these ids.
    pub(super) fn empty(ids: &[EntryId]) -> Self {
        let mut table = Self::default();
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

    /// Whether "Weitere Zeilen" can add rows.
    pub(super) fn can_grow(&self) -> bool {
        self.rows.len() + EMPTY_ROWS <= MAX_ROWS
    }

    /// The errors of every cell, row by row, for the error summary.
    pub(super) fn errors(&self) -> Vec<CellError> {
        self.rows
            .iter()
            .flat_map(|row| {
                row.errors()
                    .into_iter()
                    .map(|(target, label, error)| CellError {
                        target,
                        text: format!("Zeile {}, {label}: {error}", row.number),
                    })
            })
            .collect()
    }

    pub(super) fn has_errors(&self) -> bool {
        self.nothing || self.conflict || self.rows.iter().any(TableRow::has_errors)
    }

    /// The least share of a data column, for the script that moves the
    /// column lines.
    pub(super) fn column_min(&self) -> u16 {
        columns::MIN
    }

    /// The width of the row number column, for `<col width>`.
    pub(super) fn row_number_width(&self) -> u16 {
        columns::ROW_NUMBER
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

/// Reads the table from the form's fields as a browser sends them: the
/// controls of every row under the same names, in row order. `None` if
/// the fields don't make whole rows with valid ids, or too many.
pub(super) fn read(pairs: &[(String, String)]) -> Option<(EntryTable, Action)> {
    let mut columns: [Vec<&str>; 5] = Default::default();
    let mut action = Action::Save;
    for (name, value) in pairs {
        let column = match name.as_str() {
            "entry" => 0,
            "reference" => 1,
            "date" => 2,
            "amount" => 3,
            "description" => 4,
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
    let [ids, references, dates, amounts, descriptions] = columns;
    let mut table = EntryTable::default();
    let cells = ids
        .into_iter()
        .zip(references)
        .zip(dates)
        .zip(amounts)
        .zip(descriptions);
    for (index, ((((id, reference), date), amount), description)) in cells.enumerate() {
        table.rows.push(TableRow {
            number: index + 1,
            id: EntryId::parse(id)?.to_string(),
            reference: reference.to_owned(),
            date: date.to_owned(),
            amount: amount.to_owned(),
            description: description.to_owned(),
            ..TableRow::default()
        });
    }
    Some((table, action))
}

/// What checking the table found.
#[derive(Debug)]
pub(super) enum Checked {
    /// Every filled row reads as a payment of the tax year; these are to
    /// be stored.
    Ready(Vec<(EntryId, Entry)>),
    /// Not to be stored yet: the table shows why, with every value.
    NotYet,
}

/// Checks every filled row of `table` for `year`. Completes short dates,
/// shows readable dates and amounts in their usual form with the kind
/// their sign gives, and marks every cell that is wrong.
pub(super) fn check(table: &mut EntryTable, year: TaxYear) -> Checked {
    let full_year = i16::try_from(year.get()).ok();
    let mut ready = Vec::new();
    let mut filled = 0;
    for row in &mut table.rows {
        if row.is_empty() {
            continue;
        }
        filled += 1;
        if let Some(completed) = full_year.and_then(|y| german::complete_short_date(&row.date, y)) {
            row.date = completed;
            table.completed = true;
        }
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
            (Ok(entry), Ok(_)) => {
                // Checked when read.
                if let Some(id) = EntryId::parse(&row.id) {
                    ready.push((id, entry));
                }
            }
            (result, signed) => {
                let errors = result.err().unwrap_or_default();
                row.reference_error = errors.reference;
                row.date_error = errors.date;
                row.amount_error = signed.err().or(errors.amount);
                row.description_error = errors.description;
            }
        }
    }
    table.nothing = filled == 0;
    if table.has_errors() || table.completed {
        Checked::NotYet
    } else {
        Checked::Ready(ready)
    }
}

fn kind_code(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Receipt => "receipt",
        EntryKind::Expense => "expense",
    }
}

/// Reads a signed amount: without a sign or with `+` a receipt, with `-`
/// an expense. Returns the kind and the amount without its sign.
fn read_signed(text: &str) -> Result<(EntryKind, Eur), &'static str> {
    let amount = german::parse_signed_typed_amount(text).map_err(|err| match err {
        AmountError::Empty => {
            "Betrag eingeben, zum Beispiel 1.200,00 für eine Einnahme oder -49,90 für eine Ausgabe."
        }
        AmountError::DotAsDecimal | AmountError::Format => {
            "Betrag wie 1.234,50 eingeben, mit Minus davor für eine Ausgabe, zum Beispiel -49,90."
        }
        AmountError::TooLarge => TOO_LARGE,
    })?;
    if amount == Eur::ZERO {
        Err("Ein Betrag von 0,00 € ist keine Zahlung.")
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
        reference: &str,
        date: &str,
        amount: &str,
        description: &str,
    ) -> Vec<(String, String)> {
        pairs(&[
            ("entry", id),
            ("reference", reference),
            ("date", date),
            ("amount", amount),
            ("description", description),
        ])
    }

    fn year() -> TaxYear {
        TaxYear::new(2026).unwrap()
    }

    #[test]
    fn rows_are_read_in_order_and_must_be_whole() {
        let sent = [
            row(ID1, "RE-1", "1.2.2026", "-12,5", "Porto"),
            row(ID2, "", "", "", ""),
        ]
        .concat();
        let (table, action) = read(&sent).unwrap();
        assert_eq!(action, Action::Save);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.rows[0].number, 1);
        assert_eq!(table.rows[0].reference, "RE-1");
        assert_eq!(table.rows[1].id, ID2);

        let mut missing = sent.clone();
        missing.retain(|(name, value)| !(name == "amount" && value.is_empty()));
        assert!(read(&missing).is_none(), "a row without its amount cell");
        assert!(
            read(&row("123", "", "", "", "")).is_none(),
            "a malformed id"
        );
        assert!(read(&[]).is_none());
        let more = [row(ID1, "", "", "", ""), pairs(&[("action", "more")])].concat();
        assert_eq!(read(&more).unwrap().1, Action::MoreRows);
    }

    #[test]
    fn too_many_rows_are_refused() {
        let rows: Vec<_> = (0..=MAX_ROWS)
            .flat_map(|_| row(ID1, "", "", "", ""))
            .collect();
        assert!(read(&rows).is_none());
    }

    #[test]
    fn the_sign_tells_receipts_from_expenses() {
        let sent = [
            row(ID1, " RE-7 ", "01.02.2026", "-12.5", " Porto "),
            row(ID2, "", "03.02.2026", "+1 200", "Honorar"),
        ]
        .concat();
        let (mut table, _) = read(&sent).unwrap();
        let Checked::Ready(ready) = check(&mut table, year()) else {
            panic!("refused a valid table");
        };
        assert_eq!(ready.len(), 2);
        assert_eq!(ready[0].1.kind, EntryKind::Expense);
        assert_eq!(ready[0].1.amount.get().cents(), 1_250);
        assert_eq!(ready[0].1.reference.as_ref().unwrap().as_str(), "RE-7");
        assert_eq!(ready[1].1.kind, EntryKind::Receipt);
        assert_eq!(ready[1].1.amount.get().cents(), 120_000);
        assert_eq!(ready[1].1.reference, None);
        assert_eq!(table.rows[0].amount, "-12,50");
        assert_eq!(table.rows[1].amount, "1.200,00");
    }

    #[test]
    fn a_row_with_only_a_reference_is_checked() {
        let (mut table, _) =
            read(&[row(ID1, "RE-1", "", "", ""), row(ID2, "", "", "", "")].concat()).unwrap();
        assert!(matches!(check(&mut table, year()), Checked::NotYet));
        let targets: Vec<String> = table
            .errors()
            .into_iter()
            .map(|error| error.target)
            .collect();
        assert_eq!(
            targets,
            ["date-1", "amount-1"],
            "the reference names the payment"
        );
    }

    #[test]
    fn every_wrong_cell_is_marked_and_listed() {
        let sent = [
            row(ID1, &"x".repeat(51), "31.04.2026", "12,505", "x"),
            row(ID2, "", "01.01.2025", "0", ""),
        ]
        .concat();
        let (mut table, _) = read(&sent).unwrap();
        assert!(matches!(check(&mut table, year()), Checked::NotYet));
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
        assert!(errors[2].text.contains("mit Minus davor für eine Ausgabe"));
        assert_eq!(
            errors[4].text,
            "Zeile 2, Betrag: Ein Betrag von 0,00 € ist keine Zahlung."
        );
        assert!(table.has_errors());
        assert!(table.rows[0].has_errors());
        // Values stay as typed where they can't be read.
        assert_eq!(table.rows[0].date, "31.04.2026");
        assert_eq!(table.rows[0].amount, "12,505");
    }

    #[test]
    fn short_dates_are_completed_and_shown_before_storing() {
        let sent = row(ID1, "", "15.1.", "100", "Honorar");
        let (mut table, _) = read(&sent).unwrap();
        assert!(matches!(check(&mut table, year()), Checked::NotYet));
        assert!(table.completed);
        assert!(!table.has_errors());
        assert_eq!(table.rows[0].date, "15.01.2026");

        // Sent again as shown, it is ready.
        let again = row(
            ID1,
            "",
            &table.rows[0].date,
            &table.rows[0].amount,
            "Honorar",
        );
        let (mut table, _) = read(&again).unwrap();
        assert!(matches!(check(&mut table, year()), Checked::Ready(_)));
    }

    #[test]
    fn a_table_without_filled_rows_says_so() {
        let (mut table, _) = read(&row(ID1, " ", "", "", "")).unwrap();
        assert!(matches!(check(&mut table, year()), Checked::NotYet));
        assert!(table.nothing);
        assert!(table.has_errors());
    }

    #[test]
    fn rows_can_be_added_up_to_the_limit() {
        let id = EntryId::parse(ID1).unwrap();
        let mut table = EntryTable::empty(&[id; EMPTY_ROWS]);
        assert_eq!(table.rows.last().unwrap().number, EMPTY_ROWS);
        assert!(table.can_grow());
        table.add_rows(&vec![id; MAX_ROWS - EMPTY_ROWS]);
        assert!(!table.can_grow());
    }
}

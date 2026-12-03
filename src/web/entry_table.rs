//! The table for new receipts and expenses on the entries page: one row
//! per payment, one native control per cell, so it works without
//! JavaScript.
//!
//! Every row carries an entry id handed out with the table, so sending
//! the same table twice stores its payments once. Saving checks every
//! filled row and stores all of them in one transaction, or none: a row
//! with an error keeps the whole table, with every value, on the page.
//! Empty rows are left out. A date written without its year is completed
//! to the tax year and shown completed before anything is stored.

use super::entries::EntryFields;
use crate::domain::entry::Entry;
use crate::domain::period::TaxYear;
use crate::german;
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
    pub(super) kind: String,
    pub(super) date: String,
    pub(super) amount: String,
    pub(super) description: String,
    pub(super) kind_error: Option<&'static str>,
    pub(super) date_error: Option<String>,
    pub(super) amount_error: Option<&'static str>,
    pub(super) description_error: Option<&'static str>,
}

impl TableRow {
    fn is_empty(&self) -> bool {
        self.kind.is_empty()
            && self.date.trim().is_empty()
            && self.amount.trim().is_empty()
            && self.description.trim().is_empty()
    }

    fn fields(&self) -> EntryFields {
        EntryFields {
            reference: String::new(),
            kind: (!self.kind.is_empty()).then(|| self.kind.clone()),
            date: self.date.clone(),
            amount: self.amount.clone(),
            description: self.description.clone(),
        }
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
        let mut errors = Vec::new();
        for row in &self.rows {
            let cells = [
                ("kind", "Art", row.kind_error.map(str::to_owned)),
                ("date", "Zahlungsdatum", row.date_error.clone()),
                ("amount", "Betrag", row.amount_error.map(str::to_owned)),
                (
                    "description",
                    "Beschreibung",
                    row.description_error.map(str::to_owned),
                ),
            ];
            for (id, label, error) in cells {
                if let Some(error) = error {
                    errors.push(CellError {
                        target: format!("{id}-{}", row.number),
                        text: format!("Zeile {}, {label}: {error}", row.number),
                    });
                }
            }
        }
        errors
    }

    pub(super) fn has_errors(&self) -> bool {
        self.nothing || self.conflict || !self.errors().is_empty()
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
            "kind" => 1,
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
    let [ids, kinds, dates, amounts, descriptions] = columns;
    let mut table = EntryTable::default();
    let cells = ids
        .into_iter()
        .zip(kinds)
        .zip(dates)
        .zip(amounts)
        .zip(descriptions);
    for (index, ((((id, kind), date), amount), description)) in cells.enumerate() {
        let id = EntryId::parse(id)?;
        if !matches!(kind, "" | "receipt" | "expense") {
            return None;
        }
        table.rows.push(TableRow {
            number: index + 1,
            id: id.to_string(),
            kind: kind.to_owned(),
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
/// shows readable dates and amounts in their usual form, and marks every
/// cell that is wrong.
pub(super) fn check(table: &mut EntryTable, year: TaxYear) -> Checked {
    let full_year = i16::try_from(year.get()).ok();
    let mut ready = Vec::new();
    let mut filled = 0;
    let mut wrong = false;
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
        if let Ok(amount) = german::parse_typed_amount(&row.amount) {
            row.amount = german::amount_for_input(amount);
        }
        match row.fields().parse(year) {
            Ok(entry) => {
                // Checked when read.
                if let Some(id) = EntryId::parse(&row.id) {
                    ready.push((id, entry));
                }
            }
            Err(errors) => {
                wrong = true;
                row.kind_error = errors.kind;
                row.date_error = errors.date;
                row.amount_error = errors.amount;
                row.description_error = errors.description;
            }
        }
    }
    table.nothing = filled == 0;
    if wrong || table.nothing || table.completed {
        Checked::NotYet
    } else {
        Checked::Ready(ready)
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
        kind: &str,
        date: &str,
        amount: &str,
        description: &str,
    ) -> Vec<(String, String)> {
        pairs(&[
            ("entry", id),
            ("kind", kind),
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
            row(ID1, "expense", "1.2.2026", "12,5", "Porto"),
            row(ID2, "", "", "", ""),
        ]
        .concat();
        let (table, action) = read(&sent).unwrap();
        assert_eq!(action, Action::Save);
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.rows[0].number, 1);
        assert_eq!(table.rows[0].description, "Porto");
        assert_eq!(table.rows[1].id, ID2);

        let mut missing = sent.clone();
        missing.retain(|(name, value)| !(name == "amount" && value.is_empty()));
        assert!(read(&missing).is_none(), "a row without its amount cell");
        assert!(
            read(&row("123", "", "", "", "")).is_none(),
            "a malformed id"
        );
        assert!(
            read(&row(ID1, "gift", "", "", "")).is_none(),
            "an unknown kind"
        );
        assert!(read(&[]).is_none());
        let more = [row(ID1, "", "", "", ""), pairs(&[("action", "more")])].concat();
        assert_eq!(read(&more).unwrap().1, Action::MoreRows);
    }

    #[test]
    fn too_many_rows_are_refused() {
        let id = EntryId::parse(ID1).unwrap();
        let rows: Vec<_> = (0..=MAX_ROWS)
            .flat_map(|_| row(&id.to_string(), "", "", "", ""))
            .collect();
        assert!(read(&rows).is_none());
    }

    #[test]
    fn filled_rows_are_checked_and_empty_ones_left_out() {
        let sent = [
            row(ID1, "expense", "01.02.2026", "12,5", " Porto "),
            row(ID2, "", " ", "", ""),
        ]
        .concat();
        let (mut table, _) = read(&sent).unwrap();
        let Checked::Ready(ready) = check(&mut table, year()) else {
            panic!("refused a valid table");
        };
        assert_eq!(ready.len(), 1);
        assert_eq!(ready[0].1.amount.get().cents(), 1_250);
        assert_eq!(table.rows[0].amount, "12,50");
    }

    #[test]
    fn every_wrong_cell_is_marked_and_listed() {
        let sent = [
            row(ID1, "", "31.04.2026", "12,505", "x"),
            row(ID2, "receipt", "01.01.2025", "-5", ""),
        ]
        .concat();
        let (mut table, _) = read(&sent).unwrap();
        assert!(matches!(check(&mut table, year()), Checked::NotYet));
        let errors = table.errors();
        let targets: Vec<&str> = errors.iter().map(|error| error.target.as_str()).collect();
        assert_eq!(
            targets,
            [
                "kind-1",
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
        assert!(table.has_errors());
        // Values stay as typed where they can't be read.
        assert_eq!(table.rows[0].date, "31.04.2026");
        assert_eq!(table.rows[0].amount, "12,505");
    }

    #[test]
    fn short_dates_are_completed_and_shown_before_storing() {
        let sent = row(ID1, "receipt", "15.1.", "100", "Honorar");
        let (mut table, _) = read(&sent).unwrap();
        assert!(matches!(check(&mut table, year()), Checked::NotYet));
        assert!(table.completed);
        assert!(!table.has_errors());
        assert_eq!(table.rows[0].date, "15.01.2026");

        // Sent again as shown, it is ready.
        let again = row(
            ID1,
            "receipt",
            &table.rows[0].date,
            &table.rows[0].amount,
            "Honorar",
        );
        let (mut table, _) = read(&again).unwrap();
        assert!(matches!(check(&mut table, year()), Checked::Ready(_)));
    }

    #[test]
    fn a_table_without_filled_rows_says_so() {
        let (mut table, _) = read(&row(ID1, "", "", "", "")).unwrap();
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

//! A case's payments as a CSV file, for a spreadsheet or a tax adviser.
//!
//! The file follows German spreadsheet conventions, so Excel and
//! LibreOffice Calc open it with a double click: semicolons between the
//! cells, a decimal comma, dates as TT.MM.JJJJ, UTF-8 with a byte order
//! mark (without one, Excel reads the file as Windows-1252) and CRLF line
//! ends. Amounts carry their sign, expenses negative, so the sum of the
//! Betrag column is receipts minus expenses.
//!
//! Every counted payment is in it once, in the order of the summary;
//! cancelled entries are left out. The file holds data only, no sums, so
//! it can be sorted, filtered or read back in.

use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

use super::{AppState, database_error};
use crate::domain::entry::{Entry, EntryKind};
use crate::german;
use crate::persistence::cases::CaseId;
use crate::persistence::entries::{self, Current};

pub(super) fn payments_url(case: CaseId) -> String {
    format!("/cases/{case}/payments.csv")
}

/// The header row, which SteuerWork's own import recognises.
const HEADER: [&str; 5] = [
    "Zahlungsdatum",
    "Einnahme/Ausgabe",
    "Beschreibung",
    "Beleg-Nr.",
    "Betrag",
];

pub(super) async fn payments(State(state): State<AppState>, Path(case): Path<String>) -> Response {
    let (case, answers) = match super::interview::load(&state, &case).await {
        Ok(loaded) => loaded,
        Err(response) => return response,
    };
    let current = match entries::list(&state.pool, state.tenant, case.id).await {
        Ok(current) => current,
        Err(err) => return database_error(&err),
    };
    let code = super::summary::data_code(case.tax_year, &answers, &current);
    let name = match case.tax_year {
        Some(year) => format!("zahlungen-{year}-{code}.csv"),
        None => format!("zahlungen-{code}.csv"),
    };
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        csv(&current),
    )
        .into_response()
}

/// The CSV file of the uncancelled entries in `current`, in their order.
fn csv(current: &[Current]) -> String {
    let mut out = String::from("\u{FEFF}");
    line(&mut out, HEADER.map(str::to_owned));
    for current in current.iter().filter(|current| !current.version.cancelled) {
        line(&mut out, row(&current.version.entry));
    }
    out
}

fn row(entry: &Entry) -> [String; 5] {
    let (kind, sign) = match entry.kind {
        EntryKind::Receipt => ("Einnahme", ""),
        EntryKind::Expense => ("Ausgabe", "-"),
    };
    let cents = entry.amount.get().cents().unsigned_abs();
    [
        german::format_date(entry.paid_on),
        kind.to_owned(),
        text(entry.description.as_ref().map(|d| d.as_str())),
        text(entry.reference.as_ref().map(|r| r.as_str())),
        format!("{sign}{},{:02}", cents / 100, cents % 100),
    ]
}

/// A text cell that no spreadsheet runs as a formula: one that starts
/// with `=`, `+`, `-`, `@`, a tab or a carriage return gets a leading
/// apostrophe, which spreadsheets read as „this is text“.
fn text(value: Option<&str>) -> String {
    let value = value.unwrap_or_default();
    if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_owned()
    }
}

fn line(out: &mut String, cells: [String; 5]) {
    for (index, cell) in cells.iter().enumerate() {
        if index > 0 {
            out.push(';');
        }
        if cell.contains([';', '"', '\r', '\n']) || cell.trim() != cell {
            out.push('"');
            out.push_str(&cell.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(cell);
        }
    }
    out.push_str("\r\n");
}

#[cfg(test)]
mod tests {
    use jiff::civil::Date;

    use super::*;
    use crate::domain::entry::{Description, PaymentAmount, Reference};
    use crate::domain::money::Eur;
    use crate::import::mapping::{self, Amounts, KindSource};
    use crate::import::table::{self, Encoding, Limits};
    use crate::persistence::entries::{EntryId, Version};

    fn entry(kind: EntryKind, month: i8, cents: i64, description: Option<&str>) -> Entry {
        Entry {
            reference: None,
            kind,
            paid_on: Date::new(2026, month, 15).unwrap(),
            amount: PaymentAmount::new(Eur::from_cents(cents)).unwrap(),
            description: description.map(|text| Description::parse(text).unwrap()),
        }
    }

    fn current(entry: Entry, cancelled: bool) -> Current {
        Current {
            id: EntryId::parse("00000000-0000-4000-8000-000000000000").unwrap(),
            version: Version {
                number: 1,
                entry,
                cancelled,
            },
        }
    }

    #[test]
    fn writes_german_cells_with_a_bom_and_crlf() {
        let mut receipt = entry(
            EntryKind::Receipt,
            1,
            123_456_789,
            Some("Honorar; Teil \"A\""),
        );
        receipt.reference = Reference::parse_optional("RE-7").unwrap();
        let file = csv(&[
            current(receipt, false),
            current(entry(EntryKind::Expense, 2, 5, None), false),
            current(entry(EntryKind::Expense, 3, 9_999, Some("Storniert")), true),
        ]);
        assert_eq!(
            file,
            "\u{FEFF}Zahlungsdatum;Einnahme/Ausgabe;Beschreibung;Beleg-Nr.;Betrag\r\n\
             15.01.2026;Einnahme;\"Honorar; Teil \"\"A\"\"\";RE-7;1234567,89\r\n\
             15.02.2026;Ausgabe;;;-0,05\r\n"
        );
    }

    #[test]
    fn text_that_a_spreadsheet_would_run_as_a_formula_stays_text() {
        for (description, cell) in [
            ("=SUMME(A1:A9)", "'=SUMME(A1:A9)"),
            ("+49 30 123", "'+49 30 123"),
            ("-Rabatt", "'-Rabatt"),
            ("@Konto", "'@Konto"),
            ("Bürobedarf = Papier", "Bürobedarf = Papier"),
        ] {
            assert_eq!(text(Some(description)), cell, "{description}");
        }
        let mut expense = entry(EntryKind::Expense, 4, 100, Some("Papier"));
        expense.reference = Reference::parse_optional("=1+1").unwrap();
        let file = csv(&[current(expense, false)]);
        assert!(
            file.ends_with("15.04.2026;Ausgabe;Papier;'=1+1;-1,00\r\n"),
            "{file}"
        );
    }

    /// The file read back through the import gives the same payments,
    /// document numbers and formula-like text included, with its own
    /// mapping suggestion and no choice made by hand.
    #[test]
    fn the_import_reads_the_file_back() {
        let mut entries = [
            entry(EntryKind::Receipt, 1, 250_000, Some("Honorar Projekt A")),
            entry(EntryKind::Expense, 1, 1_999, Some("Bürobedarf; Papier")),
            entry(EntryKind::Expense, 6, 120_000, Some("=Laptop")),
            entry(EntryKind::Receipt, 12, 1, Some("Zinsen \"Tagesgeld\"")),
        ];
        entries[0].reference = Reference::parse_optional("RE-2026-01").unwrap();
        entries[2].reference = Reference::parse_optional("-17").unwrap();
        let file = csv(&entries.clone().map(|entry| current(entry, false)));
        let text = table::decode(file.as_bytes(), Encoding::Utf8, Limits::FILE).unwrap();
        let table = table::parse(&text, Limits::FILE).unwrap();
        let mapping = mapping::suggest(&table).mapping().unwrap();
        assert!(matches!(
            mapping.amounts,
            Amounts::Single {
                kind: KindSource::Column { .. },
                ..
            }
        ));
        let read: Vec<Entry> = mapping::read(&table, &mapping)
            .unwrap()
            .into_iter()
            .map(|row| row.result.unwrap())
            .collect();
        assert_eq!(read, entries);
    }
}

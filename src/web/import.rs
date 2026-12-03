//! Pasting a table into a case: the pasted text, how it is read, which
//! column holds what, and a preview of what every row would become.
//!
//! Everything travels in one form, so it works without JavaScript: each
//! "Vorschau aktualisieren" sends the text again with the current choices.
//! The first preview takes the choices from [`mapping::suggest`]; later
//! ones keep what the user chose as long as the table keeps its columns.
//! Nothing is stored here.

use askama::Template;
use axum::Form;
use axum::extract::rejection::FormRejection;
use axum::extract::{Path, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::entries::{kind_label, list_url};
use super::{AppState, Nav, Shell, Theme, internal_error, render_with_status};
use crate::domain::entry::{Description, DescriptionError, Entry, EntryKind, Totals};
use crate::domain::period::TaxYear;
use crate::german::{self, DateError};
use crate::import::amount::{AmountError, NumberFormat};
use crate::import::mapping::{
    self, Amounts, Column, DescriptionColumns, HEADER_SEARCH_ROWS, KindSource, Mapping, Problem,
    RowReading,
};
use crate::import::table::{self, Delimiter, Limits, Row, Table, TableError};
use crate::persistence::cases::{Case, CaseId};

pub(super) fn url(case: CaseId) -> String {
    format!("{}/import", list_url(case))
}

/// The most a request to the import page may carry: the pasted text at
/// its limit, percent-encoded, which at worst triples it, plus the
/// settings. The text limit itself is checked when the table is read.
pub(super) const BODY_LIMIT: usize = 3 * Limits::PASTE.max_bytes + 64 * 1024;

/// Rows with problems named one by one at the top of the preview; the
/// table shows every row anyway.
const LISTED_PROBLEMS: usize = 20;

/// The form as sent. Every setting is optional: the first preview has
/// none, and a missing or unknown value counts as not chosen.
#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct ImportForm {
    text: String,
    delimiter: Option<String>,
    /// Which table the column settings were made for (see
    /// [`signature`]).
    mapped: Option<String>,
    format: Option<String>,
    header: Option<String>,
    date: Option<String>,
    layout: Option<String>,
    amount: Option<String>,
    kind: Option<String>,
    reading: Option<String>,
    debit: Option<String>,
    credit: Option<String>,
    description1: Option<String>,
    description2: Option<String>,
    description3: Option<String>,
    currency: Option<String>,
}

/// How cells are split, as chosen in the form.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DelimiterChoice {
    Detect,
    Fixed(Option<Delimiter>),
}

impl DelimiterChoice {
    const ALL: [Self; 5] = [
        Self::Detect,
        Self::Fixed(Some(Delimiter::Tab)),
        Self::Fixed(Some(Delimiter::Semicolon)),
        Self::Fixed(Some(Delimiter::Comma)),
        Self::Fixed(None),
    ];

    fn value(self) -> &'static str {
        match self {
            Self::Detect => "detect",
            Self::Fixed(delimiter) => delimiter_value(delimiter),
        }
    }

    fn parse(value: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|choice| Some(choice.value()) == value)
            .unwrap_or(Self::Detect)
    }
}

fn delimiter_value(delimiter: Option<Delimiter>) -> &'static str {
    match delimiter {
        Some(Delimiter::Tab) => "tab",
        Some(Delimiter::Semicolon) => "semicolon",
        Some(Delimiter::Comma) => "comma",
        None => "none",
    }
}

fn delimiter_name(delimiter: Option<Delimiter>) -> &'static str {
    match delimiter {
        Some(Delimiter::Tab) => "Tabulator",
        Some(Delimiter::Semicolon) => "Semikolon",
        Some(Delimiter::Comma) => "Komma",
        None => "keines",
    }
}

/// Whether the amounts stand in one column or in two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Single,
    DebitCredit,
}

/// Where Einnahme or Ausgabe comes from, for amounts in one column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KindChoice {
    Sign,
    Column(Column),
    Fixed(EntryKind),
}

impl KindChoice {
    fn value(self) -> String {
        match self {
            Self::Sign => "sign".to_owned(),
            Self::Column(column) => format!("column-{column}"),
            Self::Fixed(EntryKind::Receipt) => "receipt".to_owned(),
            Self::Fixed(EntryKind::Expense) => "expense".to_owned(),
        }
    }
}

/// The settings as shown: each part of a mapping, or nothing where none
/// is chosen yet.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Choices {
    format: NumberFormat,
    /// The index in [`Table::rows`] of the header row.
    header: Option<usize>,
    date: Option<Column>,
    layout: Layout,
    amount: Option<Column>,
    kind: Option<KindChoice>,
    /// Soll and Haben read the other way round than on a bank statement.
    reversed: bool,
    debit: Option<Column>,
    credit: Option<Column>,
    description: [Option<Column>; DescriptionColumns::MAX],
    currency: Option<Column>,
}

impl Choices {
    fn suggested(suggestion: &mapping::Suggestion) -> Self {
        let mut description = [None; DescriptionColumns::MAX];
        for (slot, &column) in description.iter_mut().zip(&suggestion.description) {
            *slot = Some(column);
        }
        let (kind, reversed) = match suggestion.kind {
            Some(KindSource::Sign) => (Some(KindChoice::Sign), false),
            Some(KindSource::Column { column, reversed }) => {
                (Some(KindChoice::Column(column)), reversed)
            }
            Some(KindSource::Fixed(kind)) => (Some(KindChoice::Fixed(kind)), false),
            None => (None, false),
        };
        Self {
            format: suggestion.format,
            header: suggestion.header,
            date: suggestion.date,
            layout: if suggestion.amount.is_none() && suggestion.debit_credit.is_some() {
                Layout::DebitCredit
            } else {
                Layout::Single
            },
            amount: suggestion.amount,
            kind,
            reversed,
            debit: suggestion.debit_credit.map(|(debit, _)| debit),
            credit: suggestion.debit_credit.map(|(_, credit)| credit),
            description,
            currency: suggestion.currency,
        }
    }

    /// The choices sent with the form for `table`. A value that names no
    /// column or row of it counts as not chosen.
    fn sent(form: &ImportForm, table: &Table) -> Self {
        let columns = column_count(table);
        let column = |value: &Option<String>| {
            value
                .as_deref()?
                .parse::<Column>()
                .ok()
                .filter(|&column| column < columns)
        };
        let kind = match form.kind.as_deref() {
            Some("sign") => Some(KindChoice::Sign),
            Some("receipt") => Some(KindChoice::Fixed(EntryKind::Receipt)),
            Some("expense") => Some(KindChoice::Fixed(EntryKind::Expense)),
            Some(other) => other
                .strip_prefix("column-")
                .and_then(|index| index.parse::<Column>().ok())
                .filter(|&index| index < columns)
                .map(KindChoice::Column),
            None => None,
        };
        Self {
            format: if form.format.as_deref() == Some("english") {
                NumberFormat::English
            } else {
                NumberFormat::German
            },
            header: form
                .header
                .as_deref()
                .and_then(|value| value.parse::<usize>().ok())
                .filter(|&index| index < header_candidates(table)),
            date: column(&form.date),
            layout: if form.layout.as_deref() == Some("debit-credit") {
                Layout::DebitCredit
            } else {
                Layout::Single
            },
            amount: column(&form.amount),
            kind,
            reversed: form.reading.as_deref() == Some("reversed"),
            debit: column(&form.debit),
            credit: column(&form.credit),
            description: [
                column(&form.description1),
                column(&form.description2),
                column(&form.description3),
            ],
            currency: column(&form.currency),
        }
    }

    /// The mapping these choices make, or what is missing or
    /// contradictory.
    fn mapping(&self) -> Result<Mapping, MappingErrors> {
        let mut errors = MappingErrors::default();
        if self.date.is_none() {
            errors.date = Some("Spalte mit dem Zahlungsdatum auswählen.");
        }
        let amounts = match self.layout {
            Layout::Single => {
                if self.amount.is_none() {
                    errors.amount = Some("Spalte mit dem Betrag auswählen.");
                }
                if self.kind.is_none() {
                    errors.kind = Some("Auswählen, woran Einnahmen und Ausgaben zu erkennen sind.");
                } else if self.amount.is_some() && self.kind == self.amount.map(KindChoice::Column)
                {
                    errors.kind = Some(
                        "Für Einnahme oder Ausgabe eine andere Spalte als die des Betrags auswählen. Steht dort ein Vorzeichen, „Vorzeichen des Betrags“ wählen.",
                    );
                }
                match (self.amount, self.kind) {
                    (Some(amount), Some(kind)) => Some(Amounts::Single {
                        amount,
                        kind: match kind {
                            KindChoice::Sign => KindSource::Sign,
                            KindChoice::Column(column) => KindSource::Column {
                                column,
                                reversed: self.reversed,
                            },
                            KindChoice::Fixed(kind) => KindSource::Fixed(kind),
                        },
                    }),
                    _ => None,
                }
            }
            Layout::DebitCredit => {
                if self.debit.is_none() {
                    errors.debit = Some("Spalte für Soll (Ausgaben) auswählen.");
                }
                if self.credit.is_none() {
                    errors.credit = Some("Spalte für Haben (Einnahmen) auswählen.");
                } else if self.credit == self.debit {
                    errors.credit = Some("Für Haben eine andere Spalte als für Soll auswählen.");
                }
                match (self.debit, self.credit) {
                    (Some(debit), Some(credit)) => Some(Amounts::DebitCredit { debit, credit }),
                    _ => None,
                }
            }
        };
        let chosen: Vec<Column> = self.description.iter().flatten().copied().collect();
        let description = if chosen.is_empty() {
            errors.description = Some("Mindestens eine Spalte für die Beschreibung auswählen.");
            None
        } else {
            let description = DescriptionColumns::new(chosen);
            if description.is_none() {
                errors.description = Some("Jede Spalte nur einmal für die Beschreibung auswählen.");
            }
            description
        };
        match (self.date, amounts, description) {
            (Some(date), Some(amounts), Some(description)) if !errors.any() => Ok(Mapping {
                first_row: self.header.map_or(0, |header| header + 1),
                date,
                amounts,
                description,
                currency: self.currency,
                format: self.format,
            }),
            _ => Err(errors),
        }
    }
}

/// What is wrong with the column settings, per setting.
#[derive(Debug, Default, PartialEq, Eq)]
struct MappingErrors {
    date: Option<&'static str>,
    amount: Option<&'static str>,
    kind: Option<&'static str>,
    debit: Option<&'static str>,
    credit: Option<&'static str>,
    description: Option<&'static str>,
}

impl MappingErrors {
    fn any(&self) -> bool {
        self.list().next().is_some()
    }

    /// Each error with the id of the control it belongs to, in page order.
    fn list(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        [
            ("date", self.date),
            ("amount", self.amount),
            ("kind", self.kind),
            ("debit", self.debit),
            ("credit", self.credit),
            ("description1", self.description),
        ]
        .into_iter()
        .filter_map(|(id, error)| error.map(|error| (id, error)))
    }
}

fn column_count(table: &Table) -> usize {
    table
        .rows
        .iter()
        .map(|row| row.cells.len())
        .max()
        .unwrap_or(0)
}

fn header_candidates(table: &Table) -> usize {
    table.rows.len().min(HEADER_SEARCH_ROWS)
}

/// Identifies the shape of a table that column settings were made for.
/// When the delimiter or the number of columns changes, the columns no
/// longer mean what they did, so the settings are suggested anew.
fn signature(table: &Table) -> String {
    format!(
        "{}:{}",
        delimiter_value(table.delimiter),
        column_count(table)
    )
}

/// One option of a `select`.
#[derive(Clone)]
struct Opt {
    value: String,
    label: String,
    selected: bool,
}

impl Opt {
    fn new(value: impl Into<String>, label: impl Into<String>, selected: bool) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            selected,
        }
    }
}

/// A `select` with its label, help and error.
#[derive(Clone)]
struct SelectField {
    id: &'static str,
    label: &'static str,
    help: Option<String>,
    options: Vec<Opt>,
    error: Option<&'static str>,
}

/// The column settings as form controls.
struct Settings {
    signature: String,
    format: SelectField,
    header: SelectField,
    date: SelectField,
    single: bool,
    amount: SelectField,
    kind: SelectField,
    reading: SelectField,
    debit: SelectField,
    credit: SelectField,
    descriptions: Vec<SelectField>,
    currency: SelectField,
}

/// At most this many characters of a cell name a column or row.
const LABEL_CHARS: usize = 40;

fn shorten(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() > LABEL_CHARS {
        let mut short: String = text.chars().take(LABEL_CHARS - 1).collect();
        short.push('…');
        short
    } else {
        text
    }
}

fn cell(row: &Row, column: Column) -> &str {
    row.cells.get(column).map_or("", |cell| cell.trim())
}

/// "Spalte 2 – Betrag" from the header row, or with an example from the
/// first row that has text in it.
fn column_labels(table: &Table, choices: &Choices) -> Vec<String> {
    let first_row = choices.header.map_or(0, |header| header + 1);
    (0..column_count(table))
        .map(|column| {
            let number = column + 1;
            let header = choices
                .header
                .and_then(|header| table.rows.get(header))
                .map(|row| cell(row, column))
                .filter(|text| !text.is_empty());
            if let Some(header) = header {
                return format!("Spalte {number} – {}", shorten(header));
            }
            let example = table
                .rows
                .get(first_row..)
                .unwrap_or_default()
                .iter()
                .map(|row| cell(row, column))
                .find(|text| !text.is_empty());
            match example {
                Some(example) => format!("Spalte {number}, zum Beispiel „{}“", shorten(example)),
                None => format!("Spalte {number}, leer"),
            }
        })
        .collect()
}

fn column_options(labels: &[String], chosen: Option<Column>, none: &str) -> Vec<Opt> {
    std::iter::once(Opt::new("", none, chosen.is_none()))
        .chain(labels.iter().enumerate().map(|(column, label)| {
            Opt::new(column.to_string(), label.clone(), chosen == Some(column))
        }))
        .collect()
}

fn settings(table: &Table, choices: &Choices, errors: &MappingErrors) -> Settings {
    let labels = column_labels(table, choices);
    let select = |id, label, help: Option<String>, options, error| SelectField {
        id,
        label,
        help,
        options,
        error,
    };
    let header_options = std::iter::once(Opt::new(
        "none",
        "Keine, alle Zeilen enthalten Zahlungen",
        choices.header.is_none(),
    ))
    .chain(
        table.rows[..header_candidates(table)]
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let cells: Vec<&str> = row
                    .cells
                    .iter()
                    .map(|cell| cell.trim())
                    .filter(|cell| !cell.is_empty())
                    .collect();
                Opt::new(
                    index.to_string(),
                    format!("Zeile {}: {}", row.line, shorten(&cells.join(" | "))),
                    choices.header == Some(index),
                )
            }),
    )
    .collect();
    let mut kind_options = vec![
        Opt::new("", "Bitte auswählen", choices.kind.is_none()),
        Opt::new(
            "sign",
            "Vorzeichen des Betrags: minus ist eine Ausgabe",
            choices.kind == Some(KindChoice::Sign),
        ),
        Opt::new(
            "receipt",
            "Alle Zeilen sind Einnahmen",
            choices.kind == Some(KindChoice::Fixed(EntryKind::Receipt)),
        ),
        Opt::new(
            "expense",
            "Alle Zeilen sind Ausgaben",
            choices.kind == Some(KindChoice::Fixed(EntryKind::Expense)),
        ),
    ];
    kind_options.extend(labels.iter().enumerate().map(|(column, label)| {
        let choice = KindChoice::Column(column);
        Opt::new(choice.value(), label.clone(), choices.kind == Some(choice))
    }));
    let descriptions = (0..DescriptionColumns::MAX)
        .map(|index| {
            let chosen = choices.description[index];
            let (id, label, none) = match index {
                0 => ("description1", "Beschreibung", "Bitte auswählen"),
                1 => ("description2", "Beschreibung, 2. Teil", "Kein weiterer Teil"),
                _ => ("description3", "Beschreibung, 3. Teil", "Kein weiterer Teil"),
            };
            let help = (index == 0).then(|| {
                format!(
                    "Bis zu drei Spalten, zum Beispiel erst Empfänger, dann Verwendungszweck. Sie werden mit „ – “ verbunden, höchstens {} Zeichen.",
                    Description::MAX_CHARS
                )
            });
            select(
                id,
                label,
                help,
                column_options(&labels, chosen, none),
                (index == 0).then_some(errors.description).flatten(),
            )
        })
        .collect();
    Settings {
        signature: signature(table),
        format: select(
            "format",
            "Zahlenformat",
            Some("Wie Beträge geschrieben sind. Im englischen Format steht der Punkt vor den Cent.".to_owned()),
            vec![
                Opt::new("german", "Deutsch: 1.234,50", choices.format == NumberFormat::German),
                Opt::new("english", "Englisch: 1,234.50", choices.format == NumberFormat::English),
            ],
            None,
        ),
        header: select(
            "header",
            "Überschriftenzeile",
            Some("Die Zeile mit den Spaltennamen. Sie und alle Zeilen darüber werden nicht gelesen.".to_owned()),
            header_options,
            None,
        ),
        date: select(
            "date",
            "Zahlungsdatum",
            Some("Der Tag, an dem das Geld floss, auf dem Kontoauszug meist der Buchungstag.".to_owned()),
            column_options(&labels, choices.date, "Bitte auswählen"),
            errors.date,
        ),
        single: choices.layout == Layout::Single,
        amount: select(
            "amount",
            "Betrag",
            None,
            column_options(&labels, choices.amount, "Bitte auswählen"),
            errors.amount,
        ),
        kind: select(
            "kind",
            "Einnahme oder Ausgabe",
            Some("Woran zu erkennen ist, ob Geld eingegangen oder abgeflossen ist: am Vorzeichen, an einer Spalte wie „Soll/Haben“, oder für alle Zeilen gleich.".to_owned()),
            kind_options,
            errors.kind,
        ),
        reading: select(
            "reading",
            "Soll und Haben lesen",
            Some("Nur für eine Spalte mit Soll und Haben (S/H, Debit/Credit). Kontoauszüge schreiben Abbuchungen als Soll; manche Buchhaltungen buchen das Konto umgekehrt.".to_owned()),
            vec![
                Opt::new("bank", "Wie auf dem Kontoauszug: Soll ist eine Ausgabe, Haben eine Einnahme", !choices.reversed),
                Opt::new("reversed", "Umgekehrt: Soll ist eine Einnahme, Haben eine Ausgabe", choices.reversed),
            ],
            None,
        ),
        debit: select(
            "debit",
            "Soll: abgeflossenes Geld (Ausgaben)",
            None,
            column_options(&labels, choices.debit, "Bitte auswählen"),
            errors.debit,
        ),
        credit: select(
            "credit",
            "Haben: eingegangenes Geld (Einnahmen)",
            None,
            column_options(&labels, choices.credit, "Bitte auswählen"),
            errors.credit,
        ),
        descriptions,
        currency: select(
            "currency",
            "Währung",
            Some("Gibt es eine Spalte mit der Währung, werden Zeilen in anderen Währungen als Euro nicht übernommen.".to_owned()),
            column_options(&labels, choices.currency, "Keine Spalte mit der Währung"),
            None,
        ),
    }
}

/// One row of the preview.
struct PreviewRow {
    line: usize,
    date: String,
    kind: &'static str,
    description: String,
    amount: String,
    /// Empty if the row reads as a payment of the tax year.
    reasons: Vec<String>,
}

/// A row that can't become a payment, named at the top of the preview.
struct Listed {
    line: usize,
    reasons: String,
}

struct Preview {
    rows: Vec<PreviewRow>,
    /// The source line of the first row read, if rows above it are
    /// skipped.
    skipped_until: Option<usize>,
    readable: usize,
    problems: Vec<Listed>,
    /// Rows with problems beyond those listed.
    more_problems: usize,
    receipts: String,
    expenses: String,
    receipt_count: usize,
    expense_count: usize,
}

fn preview(
    table: &Table,
    mapping: &Mapping,
    readings: Vec<RowReading>,
    year: TaxYear,
) -> Option<Preview> {
    let rows = table.rows.get(mapping.first_row..).unwrap_or_default();
    let mut counted: Vec<Entry> = Vec::new();
    let mut preview_rows = Vec::with_capacity(readings.len());
    for (row, reading) in rows.iter().zip(readings) {
        let preview_row = match reading.result {
            Ok(entry) => {
                let reasons = if entry.paid_in(year) {
                    Vec::new()
                } else {
                    vec![format!(
                        "Zahlung aus {}, gehört nicht in das Steuerjahr {year}.",
                        entry.paid_on.year()
                    )]
                };
                let shown = PreviewRow {
                    line: reading.line,
                    date: german::format_date(entry.paid_on),
                    kind: kind_label(entry.kind),
                    description: entry.description.as_str().to_owned(),
                    amount: german::format_amount(entry.amount.get()),
                    reasons,
                };
                if shown.reasons.is_empty() {
                    counted.push(entry);
                }
                shown
            }
            Err(problems) => PreviewRow {
                line: reading.line,
                date: cell(row, mapping.date).to_owned(),
                kind: "",
                description: mapping.description.text(row),
                amount: match mapping.amounts {
                    Amounts::Single { amount, .. } => cell(row, amount).to_owned(),
                    Amounts::DebitCredit { debit, credit } => [cell(row, debit), cell(row, credit)]
                        .into_iter()
                        .filter(|text| !text.is_empty())
                        .collect::<Vec<_>>()
                        .join(" / "),
                },
                reasons: problems
                    .iter()
                    .map(|&problem| problem_message(problem))
                    .collect(),
            },
        };
        preview_rows.push(preview_row);
    }
    let totals = Totals::of(&counted).ok()?;
    let count = |kind| counted.iter().filter(|entry| entry.kind == kind).count();
    let with_problems: Vec<&PreviewRow> = preview_rows
        .iter()
        .filter(|row| !row.reasons.is_empty())
        .collect();
    Some(Preview {
        skipped_until: (mapping.first_row > 0)
            .then(|| rows.first().map(|row| row.line))
            .flatten(),
        readable: counted.len(),
        problems: with_problems
            .iter()
            .take(LISTED_PROBLEMS)
            .map(|row| Listed {
                line: row.line,
                reasons: row.reasons.join(" "),
            })
            .collect(),
        more_problems: with_problems.len().saturating_sub(LISTED_PROBLEMS),
        receipts: german::format_amount(totals.receipts),
        expenses: german::format_amount(totals.expenses),
        receipt_count: count(EntryKind::Receipt),
        expense_count: count(EntryKind::Expense),
        rows: preview_rows,
    })
}

fn problem_message(problem: Problem) -> String {
    match problem {
        Problem::Date(DateError::Empty) => "Zahlungsdatum fehlt.",
        Problem::Date(DateError::Format) => {
            "Zahlungsdatum nicht lesbar. Lesbar sind Daten wie 15.03.2026 oder 2026-03-15."
        }
        Problem::Date(DateError::NoSuchDay) => "Diesen Tag gibt es im Kalender nicht.",
        Problem::Amount(AmountError::Empty) => "Betrag fehlt.",
        Problem::Amount(AmountError::Format) => "Betrag nicht lesbar.",
        Problem::Amount(AmountError::OtherFormat) => {
            "Betrag passt nicht zum gewählten Zahlenformat."
        }
        Problem::Amount(AmountError::NotEuro) | Problem::NotEuro => {
            "In einer anderen Währung als Euro."
        }
        Problem::Amount(AmountError::TooLarge) | Problem::TooLarge => {
            "Betrag über 999.999.999,99 €."
        }
        Problem::NoAmount => "Weder bei Soll noch bei Haben steht ein Betrag.",
        Problem::TwoAmounts => "Bei Soll und bei Haben steht ein Betrag, nur einer ist möglich.",
        Problem::Zero => "Betrag ist 0,00 €.",
        Problem::UnknownKind => "Nicht zu erkennen, ob Einnahme oder Ausgabe.",
        Problem::SignContradictsKind => "Das Vorzeichen widerspricht Einnahme oder Ausgabe.",
        Problem::NoCurrency => "Währung fehlt.",
        Problem::Description(DescriptionError::Empty) => "Beschreibung fehlt.",
        Problem::Description(DescriptionError::TooLong) => {
            return format!(
                "Beschreibung länger als {} Zeichen. Weniger Spalten für die Beschreibung wählen.",
                Description::MAX_CHARS
            );
        }
    }
    .to_owned()
}

/// Groups the digits of a count the German way, such as `5.000`.
fn count_text(count: usize) -> String {
    let digits = count.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(digit);
    }
    grouped
}

fn table_message(error: TableError) -> String {
    const SPLIT: &str = "Die Tabelle in mehreren Teilen einfügen.";
    const CHECK: &str = "Den Text prüfen oder ein anderes Trennzeichen wählen.";
    match error {
        TableError::Empty => {
            "Keine Tabelle eingefügt. Zellen in der Tabellenkalkulation markieren, kopieren und hier einfügen.".to_owned()
        }
        TableError::TooLarge { limit } => format!(
            "Der Text ist größer als {} MiB. {SPLIT}",
            count_text(limit / (1024 * 1024))
        ),
        TableError::TooManyRows { line, limit } => format!(
            "Mehr als {} Zeilen, die letzte gelesene endet vor Zeile {line}. {SPLIT}",
            count_text(limit)
        ),
        TableError::TooManyColumns { line, limit } => format!(
            "Zeile {line} hat mehr als {} Spalten. {CHECK}",
            count_text(limit)
        ),
        TableError::CellTooLong {
            line,
            column,
            limit,
        } => format!(
            "In Zeile {line}, Spalte {column} stehen mehr als {} Zeichen. {CHECK}",
            count_text(limit)
        ),
        TableError::UnclosedQuote { line } => {
            format!("Das Anführungszeichen in Zeile {line} wird nirgends geschlossen. {CHECK}")
        }
        TableError::TextAfterQuote { line } => format!(
            "In Zeile {line} folgt auf ein schließendes Anführungszeichen weiterer Text. {CHECK}"
        ),
        TableError::Nul { line } => {
            format!("Zeile {line} enthält ein Nullzeichen, das in keiner Tabelle vorkommt.")
        }
        // Only files have an encoding; pasted text is always Unicode.
        TableError::Utf16
        | TableError::NotUtf8 { .. }
        | TableError::NotWindows1252 { .. }
        | TableError::LooksLikeUtf8 => "Der Text ist nicht lesbar.".to_owned(),
    }
}

#[derive(Template)]
#[template(path = "entries_import.html")]
struct ImportPage {
    shell: Shell,
    year: TaxYear,
    action: String,
    list_url: String,
    text: String,
    /// Whether text was sent, so the delimiter can be chosen.
    sent: bool,
    delimiter: Vec<Opt>,
    /// The delimiter the table was read with.
    delimiter_used: Option<&'static str>,
    text_error: Option<String>,
    settings: Option<Settings>,
    errors: MappingErrors,
    format_error: Option<String>,
    /// The column settings were suggested anew because the columns changed.
    renewed: bool,
    /// Soll and Haben are suggested reversed, or the columns swapped,
    /// because of the signs.
    reversed_by_sign: Option<Layout>,
    preview: Option<Preview>,
}

impl ImportPage {
    fn has_errors(&self) -> bool {
        self.text_error.is_some() || self.errors.any() || self.format_error.is_some()
    }
}

fn empty_page(shell: Shell, case: &Case, year: TaxYear) -> ImportPage {
    ImportPage {
        shell: shell.with_case(case),
        year,
        action: url(case.id),
        list_url: list_url(case.id),
        text: String::new(),
        sent: false,
        delimiter: Vec::new(),
        delimiter_used: None,
        text_error: None,
        settings: None,
        errors: MappingErrors::default(),
        format_error: None,
        renewed: false,
        reversed_by_sign: None,
        preview: None,
    }
}

pub(super) async fn form(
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
    render_with_status(
        StatusCode::OK,
        &empty_page(Shell::new(Nav::Entries, theme, &uri), &case, year),
    )
}

/// Shows the preview of the pasted text with the chosen settings.
pub(super) async fn show_preview(
    State(state): State<AppState>,
    theme: Theme,
    uri: Uri,
    Path(case): Path<String>,
    form: Result<Form<ImportForm>, FormRejection>,
) -> Response {
    let case = match super::load_case(&state, &case).await {
        Ok(case) => case,
        Err(response) => return response,
    };
    let Some(year) = case.tax_year else {
        return Redirect::to(&list_url(case.id)).into_response();
    };
    let shell = Shell::new(Nav::Entries, theme, &uri);
    let form = match form {
        Ok(Form(form)) => form,
        Err(rejection) if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE => {
            // The text is gone; say why, with the limit it exceeded.
            let page = ImportPage {
                text_error: Some(table_message(TableError::TooLarge {
                    limit: Limits::PASTE.max_bytes,
                })),
                ..empty_page(shell, &case, year)
            };
            return render_with_status(StatusCode::PAYLOAD_TOO_LARGE, &page);
        }
        Err(_) => return (StatusCode::BAD_REQUEST, "Ungültige Anfrage.").into_response(),
    };
    let Some(page) = build(form, shell, &case, year) else {
        return internal_error();
    };
    let status = if page.has_errors() {
        StatusCode::UNPROCESSABLE_ENTITY
    } else {
        StatusCode::OK
    };
    render_with_status(status, &page)
}

/// The page for the sent form, or `None` if the rows add up to more than
/// any amount can hold.
fn build(form: ImportForm, shell: Shell, case: &Case, year: TaxYear) -> Option<ImportPage> {
    let choice = DelimiterChoice::parse(form.delimiter.as_deref());
    let parsed = match choice {
        DelimiterChoice::Detect => table::parse(&form.text, Limits::PASTE),
        DelimiterChoice::Fixed(delimiter) => {
            table::parse_with(&form.text, delimiter, Limits::PASTE)
        }
    };
    let mut page = ImportPage {
        sent: true,
        ..empty_page(shell, case, year)
    };
    let table = match parsed {
        Ok(table) => table,
        Err(error) => {
            page.delimiter = delimiter_options(choice, None);
            page.text_error = Some(table_message(error));
            page.text = form.text;
            return Some(page);
        }
    };
    page.delimiter = delimiter_options(choice, Some(table.delimiter));
    page.delimiter_used = Some(delimiter_name(table.delimiter));
    let same_table = form.mapped.as_deref() == Some(signature(&table).as_str());
    let choices = if same_table {
        Choices::sent(&form, &table)
    } else {
        page.renewed = form.mapped.is_some();
        let suggestion = mapping::suggest(&table);
        if suggestion.reversed_by_sign {
            page.reversed_by_sign = Some(if suggestion.amount.is_some() {
                Layout::Single
            } else {
                Layout::DebitCredit
            });
        }
        Choices::suggested(&suggestion)
    };
    match choices.mapping() {
        Err(errors) => {
            // Errors only once the user has had the chance to choose.
            if same_table {
                page.errors = errors;
            }
        }
        Ok(mapping) => match mapping::read(&table, &mapping) {
            Err(conflict) => {
                page.format_error = Some(format!(
                    "In Zeile {}, Spalte {} steht ein Betrag, der nur im anderen Zahlenformat lesbar ist. Damit kein Betrag falsch gelesen wird, ist keine Zeile übernommen. Das Zahlenformat prüfen.",
                    conflict.line,
                    conflict.column + 1
                ));
            }
            Ok(readings) => page.preview = Some(preview(&table, &mapping, readings, year)?),
        },
    }
    page.settings = Some(settings(&table, &choices, &page.errors));
    page.text = form.text;
    Some(page)
}

fn delimiter_options(chosen: DelimiterChoice, used: Option<Option<Delimiter>>) -> Vec<Opt> {
    DelimiterChoice::ALL
        .into_iter()
        .map(|choice| {
            let label = match choice {
                DelimiterChoice::Detect => match (chosen, used) {
                    (DelimiterChoice::Detect, Some(used)) => {
                        format!("Automatisch, erkannt: {}", delimiter_name(used))
                    }
                    _ => "Automatisch erkennen".to_owned(),
                },
                DelimiterChoice::Fixed(None) => "Keines: jede Zeile ist eine Zelle".to_owned(),
                DelimiterChoice::Fixed(delimiter) => delimiter_name(delimiter).to_owned(),
            };
            Opt::new(choice.value(), label, choice == chosen)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(text: &str) -> Table {
        table::parse(text, Limits::PASTE).unwrap()
    }

    fn form(pairs: &[(&str, &str)]) -> ImportForm {
        let mut form = ImportForm::default();
        for &(key, value) in pairs {
            let value = Some(value.to_owned());
            match key {
                "format" => form.format = value,
                "header" => form.header = value,
                "date" => form.date = value,
                "layout" => form.layout = value,
                "amount" => form.amount = value,
                "kind" => form.kind = value,
                "reading" => form.reading = value,
                "debit" => form.debit = value,
                "credit" => form.credit = value,
                "description1" => form.description1 = value,
                "description2" => form.description2 = value,
                "description3" => form.description3 = value,
                "currency" => form.currency = value,
                _ => panic!("no field {key}"),
            }
        }
        form
    }

    const SHEET: &str = "Datum\tBeschreibung\tBetrag\n\
                         15.01.2026\tHonorar\t1.200,00\n\
                         20.01.2026\tSoftware\t-49,90\n";

    #[test]
    fn suggested_choices_make_a_complete_mapping() {
        let sheet = table(SHEET);
        let choices = Choices::suggested(&mapping::suggest(&sheet));
        let mapping = choices.mapping().unwrap();
        assert_eq!(mapping.first_row, 1);
        assert_eq!(mapping.date, 0);
        assert_eq!(
            mapping.amounts,
            Amounts::Single {
                amount: 2,
                kind: KindSource::Sign
            }
        );
    }

    #[test]
    fn sent_choices_round_trip_through_the_form() {
        let sheet = table(SHEET);
        let choices = Choices::suggested(&mapping::suggest(&sheet));
        let sent = form(&[
            ("format", "german"),
            ("header", "0"),
            ("date", "0"),
            ("layout", "single"),
            ("amount", "2"),
            ("kind", "sign"),
            ("reading", "bank"),
            ("description1", "1"),
            ("description2", ""),
            ("currency", ""),
        ]);
        assert_eq!(Choices::sent(&sent, &sheet), choices);
    }

    #[test]
    fn values_naming_no_column_count_as_not_chosen() {
        let sheet = table(SHEET);
        let sent = form(&[
            ("date", "3"),
            ("amount", "-1"),
            ("kind", "column-9"),
            ("header", "30"),
            ("description1", "x"),
        ]);
        let choices = Choices::sent(&sent, &sheet);
        assert_eq!(choices.date, None);
        assert_eq!(choices.amount, None);
        assert_eq!(choices.kind, None);
        assert_eq!(choices.header, None);
        let errors = choices.mapping().unwrap_err();
        assert!(errors.date.is_some());
        assert!(errors.amount.is_some());
        assert!(errors.kind.is_some());
        assert!(errors.description.is_some());
    }

    #[test]
    fn contradictory_choices_are_refused() {
        let sheet = table(SHEET);
        let base = [("date", "0"), ("description1", "1")];
        let same_kind_and_amount = [
            &base[..],
            &[("layout", "single"), ("amount", "2"), ("kind", "column-2")],
        ]
        .concat();
        let errors = Choices::sent(&form(&same_kind_and_amount), &sheet)
            .mapping()
            .unwrap_err();
        assert!(errors.kind.is_some());

        let same_debit_and_credit = [
            &base[..],
            &[("layout", "debit-credit"), ("debit", "2"), ("credit", "2")],
        ]
        .concat();
        let errors = Choices::sent(&form(&same_debit_and_credit), &sheet)
            .mapping()
            .unwrap_err();
        assert_eq!(
            errors.credit,
            Some("Für Haben eine andere Spalte als für Soll auswählen.")
        );

        let twice = [
            ("date", "0"),
            ("amount", "2"),
            ("kind", "sign"),
            ("description1", "1"),
            ("description2", "1"),
        ];
        let errors = Choices::sent(&form(&twice), &sheet).mapping().unwrap_err();
        assert!(errors.description.is_some());
    }

    #[test]
    fn the_signature_changes_with_delimiter_and_columns() {
        let tab = table("a\tb\n");
        assert_eq!(signature(&tab), "tab:2");
        assert_eq!(signature(&table("a;b;c\n")), "semicolon:3");
        let single = table::parse_with("a\tb\n", None, Limits::PASTE).unwrap();
        assert_eq!(signature(&single), "none:1");
    }

    #[test]
    fn every_problem_has_a_message() {
        let problems = [
            Problem::Date(DateError::Empty),
            Problem::Date(DateError::Format),
            Problem::Date(DateError::NoSuchDay),
            Problem::Amount(AmountError::Empty),
            Problem::Amount(AmountError::Format),
            Problem::Amount(AmountError::OtherFormat),
            Problem::Amount(AmountError::NotEuro),
            Problem::Amount(AmountError::TooLarge),
            Problem::NoAmount,
            Problem::TwoAmounts,
            Problem::Zero,
            Problem::TooLarge,
            Problem::UnknownKind,
            Problem::SignContradictsKind,
            Problem::NoCurrency,
            Problem::NotEuro,
            Problem::Description(DescriptionError::Empty),
            Problem::Description(DescriptionError::TooLong),
        ];
        for problem in problems {
            let message = problem_message(problem);
            assert!(message.ends_with('.'), "{problem:?}: {message}");
        }
        assert!(problem_message(Problem::TooLarge).contains(
            &german::format_amount(crate::domain::entry::PaymentAmount::MAX).replace('\u{a0}', " ")
        ));
    }

    #[test]
    fn table_messages_name_the_actual_limits() {
        let limits = Limits::PASTE;
        assert!(
            table_message(TableError::TooLarge {
                limit: limits.max_bytes
            })
            .contains("größer als 1 MiB")
        );
        assert!(
            table_message(TableError::TooManyRows {
                line: 5001,
                limit: limits.max_rows
            })
            .contains("Mehr als 5.000 Zeilen")
        );
        assert!(
            table_message(TableError::CellTooLong {
                line: 2,
                column: 3,
                limit: limits.max_cell_chars
            })
            .contains("Zeile 2, Spalte 3 stehen mehr als 1.000 Zeichen")
        );
    }

    #[test]
    fn counts_are_grouped_by_thousands() {
        assert_eq!(count_text(0), "0");
        assert_eq!(count_text(999), "999");
        assert_eq!(count_text(1_000), "1.000");
        assert_eq!(count_text(1_234_567), "1.234.567");
    }

    #[test]
    fn long_cells_are_shortened_in_labels() {
        let long = "x".repeat(LABEL_CHARS + 5);
        let short = shorten(&long);
        assert_eq!(short.chars().count(), LABEL_CHARS);
        assert!(short.ends_with('…'));
        assert_eq!(shorten(" a \n b "), "a b");
    }
}

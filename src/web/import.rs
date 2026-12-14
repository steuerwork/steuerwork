//! Pasting a table or uploading a CSV or ODS file into a case: the text or file,
//! how it is read, which column holds what, a preview of what every row
//! would become, and taking the previewed payments over.
//!
//! Everything travels in one form, so it works without JavaScript: each
//! "Vorschau aktualisieren" sends the text again with the current choices.
//! The form is sent as `multipart/form-data`, so the text isn't
//! percent-encoded on the way. An uploaded file comes back with the
//! preview as a base64 copy in a hidden field and is sent again with
//! every request; nothing is kept on the server between requests.
//! The first preview takes the choices from [`mapping::suggest`]; later
//! ones keep what the user chose as long as the table keeps its columns.
//!
//! Nothing is stored before "Zahlungen übernehmen". Then the server reads
//! everything again and stores the payments only if they, their duplicate
//! states and the rows ticked to include anyway are exactly what the
//! preview showed, as a fingerprint sent with the form proves. Otherwise
//! the new preview is shown. The form carries a batch id handed out with
//! the empty form, so sending it twice stores the payments once.

use std::collections::{HashMap, HashSet};

use askama::Template;
use axum::extract::multipart::{MultipartError, MultipartRejection};
use axum::extract::{Multipart, Path, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Redirect, Response};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use sha2::{Digest, Sha256};

use super::entries::{entry_title, kind_label, list_url};
use super::{
    AppState, Nav, Shell, Theme, Viewer, database_error, internal_error, not_found, render,
    render_with_status,
};
use crate::domain::entry::{
    Description, DescriptionError, Entry, EntryKind, Reference, ReferenceError, Totals,
};
use crate::domain::period::TaxYear;
use crate::german::{self, DateError};
use crate::import::amount;
use crate::import::amount::{AmountError, NumberFormat};
use crate::import::duplicates::{self, Duplicate};
use crate::import::file::{FileName, SourceFile};
use crate::import::mapping::{
    self, Amounts, Column, DescriptionColumns, HEADER_SEARCH_ROWS, KindSource, Mapping, Note,
    Problem, RowReading,
};
use crate::import::ods::{self, OdsError, Workbook};
use crate::import::table::{self, Delimiter, Encoding, Limits, Row, Table, TableError};
use crate::persistence::cases::{Case, CaseId};
use crate::persistence::entries::{self, Current, EntryId};
use crate::persistence::imports::{self, BatchId, Imported, NewBatch, Source, Stored};

pub(super) fn url(case: CaseId) -> String {
    format!("{}/import", list_url(case))
}

fn batch_url(case: CaseId, batch: BatchId) -> String {
    format!("{}/{batch}", url(case))
}

/// The most a request to the import page may carry: a newly chosen file
/// at its limit and, next to it, the copy of the file it replaces, the
/// pasted text at its limit, and the settings. The limits themselves are
/// checked when the table is read.
pub(super) const BODY_LIMIT: usize =
    Limits::FILE.max_bytes + COPY_LIMIT + Limits::PASTE.max_bytes + 64 * 1024;

/// The length of the base64 copy of a file at its limit.
const COPY_LIMIT: usize = 4 * Limits::FILE.max_bytes.div_ceil(3);

/// Rows with problems named one by one at the top of the preview; the
/// table shows every row anyway.
const LISTED_PROBLEMS: usize = 20;

/// The form as sent. Every setting is optional: the first preview has
/// none, and a missing or unknown value counts as not chosen.
#[derive(Default)]
pub(super) struct ImportForm {
    text: String,
    /// A file chosen in the file input with this request.
    file: Option<Upload>,
    /// The base64 copy of the file previewed before, and its name.
    file_copy: Option<String>,
    file_name: Option<String>,
    encoding: Option<String>,
    /// The 1-based sheet of an ODS file.
    sheet: Option<String>,
    /// The id the payments are stored under, handed out with the form.
    batch: Option<String>,
    /// The fingerprint of the preview the user saw (see [`Plan`]).
    previewed: Option<String>,
    /// Source lines of duplicates to take over anyway.
    include: HashSet<usize>,
    /// "Zahlungen übernehmen" rather than "Vorschau aktualisieren".
    commit: bool,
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
    reference: Option<String>,
    currency: Option<String>,
}

impl ImportForm {
    /// Reads the fields of the form as the browser sent them.
    async fn read(mut multipart: Multipart) -> Result<Self, FormError> {
        let mut pairs = Vec::new();
        let mut file = None;
        while let Some(field) = multipart.next_field().await.map_err(FormError::from)? {
            let name = field.name().unwrap_or_default().to_owned();
            if name == "file" {
                let file_name = field.file_name().unwrap_or_default().to_owned();
                let bytes = field.bytes().await.map_err(FormError::from)?;
                // A browser sends an empty part when no file is chosen.
                if !file_name.is_empty() || !bytes.is_empty() {
                    file = Some(Upload {
                        name: FileName::clean(&file_name),
                        bytes: bytes.into(),
                        new: true,
                    });
                }
                continue;
            }
            let bytes = field.bytes().await.map_err(FormError::from)?;
            let value = String::from_utf8(bytes.into()).map_err(|_| FormError::Invalid)?;
            pairs.push((name, value));
        }
        Ok(Self {
            file,
            ..Self::from_pairs(pairs)
        })
    }

    /// The form from its fields as sent. `include` comes once per ticked
    /// box; unknown fields are ignored, and of a repeated one the last
    /// counts.
    fn from_pairs(pairs: Vec<(String, String)>) -> Self {
        let mut form = Self::default();
        for (key, value) in pairs {
            let slot = match key.as_str() {
                "text" => {
                    form.text = value;
                    continue;
                }
                "include" => {
                    if let Ok(line) = value.parse() {
                        form.include.insert(line);
                    }
                    continue;
                }
                "action" => {
                    form.commit = value == "commit";
                    continue;
                }
                "batch" => &mut form.batch,
                "file-copy" => &mut form.file_copy,
                "file-name" => &mut form.file_name,
                "encoding" => &mut form.encoding,
                "sheet" => &mut form.sheet,
                "previewed" => &mut form.previewed,
                "delimiter" => &mut form.delimiter,
                "mapped" => &mut form.mapped,
                "format" => &mut form.format,
                "header" => &mut form.header,
                "date" => &mut form.date,
                "layout" => &mut form.layout,
                "amount" => &mut form.amount,
                "kind" => &mut form.kind,
                "reading" => &mut form.reading,
                "debit" => &mut form.debit,
                "credit" => &mut form.credit,
                "description1" => &mut form.description1,
                "description2" => &mut form.description2,
                "description3" => &mut form.description3,
                "reference" => &mut form.reference,
                "currency" => &mut form.currency,
                _ => continue,
            };
            *slot = Some(value);
        }
        form
    }
}

impl ImportForm {
    /// Where the table comes from: a newly chosen file wins over the copy
    /// of the one previewed before. `None` if the copy isn't one this page
    /// could have sent.
    fn input(&mut self) -> Option<Input> {
        let carried = match self.file_copy.as_deref() {
            None | Some("") => None,
            Some(copy) if copy.len() > COPY_LIMIT => return None,
            Some(copy) => Some(Upload {
                name: FileName::clean(self.file_name.as_deref().unwrap_or_default()),
                bytes: BASE64.decode(copy).ok()?,
                new: false,
            }),
        };
        Some(match self.file.take().or(carried) {
            Some(_) if !self.text.trim().is_empty() => Input::Both,
            Some(file) => Input::File(file),
            None => Input::Text,
        })
    }

    /// The index of the sheet chosen, if one is.
    fn sheet(&self) -> Option<usize> {
        self.sheet.as_deref()?.parse::<usize>().ok()?.checked_sub(1)
    }

    fn encoding(&self) -> Encoding {
        if self.encoding.as_deref() == Some("windows-1252") {
            Encoding::Windows1252
        } else {
            Encoding::Utf8
        }
    }
}

/// A file as uploaded.
struct Upload {
    name: FileName,
    bytes: Vec<u8>,
    /// Chosen with this request rather than carried back.
    new: bool,
}

/// What the table is read from.
enum Input {
    Text,
    File(Upload),
    /// Text and a file, which is refused rather than one of them chosen.
    Both,
}

/// Why a sent form could not be read.
enum FormError {
    /// The request is larger than [`BODY_LIMIT`].
    TooLarge,
    /// Not a form that a browser sends for this page.
    Invalid,
}

impl From<MultipartError> for FormError {
    fn from(error: MultipartError) -> Self {
        if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
            Self::TooLarge
        } else {
            Self::Invalid
        }
    }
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
    reference: Option<Column>,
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
            reference: suggestion.reference,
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
            reference: column(&form.reference),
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
                reference: self.reference,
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
/// When the delimiter, the sheet of an ODS file or the number of columns
/// changes, the columns no longer mean what they did, so the settings are
/// suggested anew.
fn signature(table: &Table, sheet: Option<usize>) -> String {
    let split = match sheet {
        Some(sheet) => format!("sheet-{}", sheet + 1),
        None => delimiter_value(table.delimiter).to_owned(),
    };
    format!("{split}:{}", column_count(table))
}

/// One option of a `select`.
#[derive(Clone)]
pub(super) struct Opt {
    pub(super) value: String,
    pub(super) label: String,
    pub(super) selected: bool,
}

impl Opt {
    pub(super) fn new(value: impl Into<String>, label: impl Into<String>, selected: bool) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            selected,
        }
    }
}

/// A `select` with its label, help and error.
#[derive(Clone)]
pub(super) struct SelectField {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    pub(super) help: Option<String>,
    pub(super) options: Vec<Opt>,
    pub(super) error: Option<String>,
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
    reference: SelectField,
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

fn settings(
    table: &Table,
    signature: String,
    choices: &Choices,
    errors: &MappingErrors,
) -> Settings {
    let labels = column_labels(table, choices);
    let select = |id, label, help: Option<String>, options, error: Option<&str>| SelectField {
        id,
        label,
        help,
        options,
        error: error.map(str::to_owned),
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
        signature,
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
        reference: select(
            "reference",
            "Beleg-Nr.",
            Some("Die Nummer der Rechnung oder Quittung, falls die Tabelle eine solche Spalte hat. Sie hilft, den Beleg später wiederzufinden.".to_owned()),
            column_options(&labels, choices.reference, "Keine Spalte mit Beleg-Nr."),
            None,
        ),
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
    /// The document number, when the mapping has a column for it.
    reference: Option<String>,
    amount: String,
    /// Empty if the row reads as a payment of the tax year.
    reasons: Vec<String>,
    /// Where its date and amount came from in a spreadsheet document, if
    /// that is worth knowing.
    notes: Vec<String>,
    /// Why the payment may be recorded already, if it may.
    duplicate: Option<DuplicateNote>,
    /// A duplicate ticked to be taken over anyway.
    included: bool,
}

/// Why a payment may be recorded already, with a link to what it
/// matches: "{before}<a href={url}>{link}</a>{after}".
struct DuplicateNote {
    before: &'static str,
    url: String,
    link: String,
    after: &'static str,
}

/// Which readable payments are taken over: the duplicate state of each,
/// the payments to store, and a fingerprint of all of it.
///
/// The fingerprint covers every readable row with its values, its state
/// and whether it is ticked. Equal fingerprints mean that storing now
/// stores exactly the payments the preview showed.
struct Plan {
    states: Vec<Duplicate<EntryId>>,
    to_commit: Vec<Imported>,
    fingerprint: String,
}

fn plan(readable: &[Imported], current: &[Current], include: &HashSet<usize>) -> Plan {
    let rows: Vec<&Entry> = readable.iter().map(|row| &row.entry).collect();
    let states = duplicates::classify(
        &rows,
        current
            .iter()
            .filter(|current| !current.version.cancelled)
            .map(|current| (current.id, &current.version.entry)),
    );
    let mut hasher = Sha256::new();
    let mut to_commit = Vec::new();
    for (row, state) in readable.iter().zip(&states) {
        let included = state.is_new() || include.contains(&row.line);
        let state_text = match state {
            Duplicate::New => "new".to_owned(),
            Duplicate::Exact(id) => format!("exact {id}"),
            Duplicate::Likely(id) => format!("likely {id}"),
            Duplicate::Repeat(index) => format!("repeat {}", readable[*index].line),
        };
        let entry = &row.entry;
        let fields = [
            row.line.to_string(),
            entry.paid_on.to_string(),
            kind_label(entry.kind).to_owned(),
            entry.amount.get().cents().to_string(),
            entry
                .description
                .as_ref()
                .map_or("", |description| description.as_str())
                .to_owned(),
            entry
                .reference
                .as_ref()
                .map_or("", |reference| reference.as_str())
                .to_owned(),
            state_text,
            included.to_string(),
        ];
        for field in fields {
            hasher.update((field.len() as u64).to_le_bytes());
            hasher.update(field.as_bytes());
        }
        if included {
            to_commit.push(row.clone());
        }
    }
    let fingerprint = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Plan {
        states,
        to_commit,
        fingerprint,
    }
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
    /// Rows that read as payments of the tax year, duplicates included.
    readable: usize,
    problems: Vec<Listed>,
    /// Rows with problems beyond those listed.
    more_problems: usize,
    /// Readable rows that may be recorded already.
    duplicates: usize,
    /// The totals and counts of the payments to take over.
    receipts: String,
    expenses: String,
    receipt_count: usize,
    expense_count: usize,
    /// See [`Plan`].
    fingerprint: String,
}

impl Preview {
    fn commit_count(&self) -> usize {
        self.receipt_count + self.expense_count
    }
}

/// The preview of `readings`, with the readable payments of the tax year
/// and what [`plan`] made of them, or `None` if the payments to take over
/// add up to more than any amount can hold.
fn preview(
    case: CaseId,
    table: &Table,
    mapping: &Mapping,
    readings: Vec<RowReading>,
    year: TaxYear,
    current: &[Current],
    include: &HashSet<usize>,
) -> Option<(Preview, Vec<Imported>)> {
    let rows = table.rows.get(mapping.first_row..).unwrap_or_default();
    let mut readable: Vec<Imported> = Vec::new();
    let mut preview_rows = Vec::with_capacity(readings.len());
    for (row, reading) in rows.iter().zip(readings) {
        let notes = reading.notes.iter().map(note_message).collect();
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
                    description: entry_title(&entry),
                    reference: entry.reference.as_ref().map(|r| r.as_str().to_owned()),
                    amount: german::format_amount(entry.amount.get()),
                    reasons,
                    notes,
                    duplicate: None,
                    included: false,
                };
                if shown.reasons.is_empty() {
                    readable.push(Imported {
                        line: reading.line,
                        entry,
                    });
                }
                shown
            }
            Err(problems) => PreviewRow {
                line: reading.line,
                date: cell(row, mapping.date).to_owned(),
                kind: "",
                description: mapping.description.text(row),
                reference: mapping
                    .reference
                    .map(|column| cell(row, column).to_owned())
                    .filter(|text| !text.is_empty()),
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
                notes,
                duplicate: None,
                included: false,
            },
        };
        preview_rows.push(preview_row);
    }
    let plan = plan(&readable, current, include);
    let stored: HashMap<EntryId, &Entry> = current
        .iter()
        .map(|current| (current.id, &current.version.entry))
        .collect();
    let mut states = readable.iter().zip(&plan.states);
    let entry_note = |before, id: EntryId, after| DuplicateNote {
        before,
        url: format!("{}/{id}", list_url(case)),
        link: stored
            .get(&id)
            .map_or_else(String::new, |entry| format!("„{}“", entry_title(entry))),
        after,
    };
    for shown in preview_rows.iter_mut().filter(|row| row.reasons.is_empty()) {
        let Some((row, state)) = states.next() else {
            break;
        };
        shown.duplicate = match *state {
            Duplicate::New => None,
            Duplicate::Exact(id) => Some(entry_note(
                "Schon erfasst als ",
                id,
                ", mit gleichem Tag, Betrag, gleicher Art und Beschreibung.",
            )),
            Duplicate::Likely(id) => Some(entry_note(
                "Vielleicht schon erfasst: ",
                id,
                " hat denselben Tag und Betrag.",
            )),
            Duplicate::Repeat(index) => {
                let line = readable[index].line;
                Some(DuplicateNote {
                    before: "Gleiche Zahlung wie in ",
                    url: format!("#line-{line}"),
                    link: format!("Zeile {line}"),
                    after: ".",
                })
            }
        };
        shown.included = shown.duplicate.is_some() && include.contains(&row.line);
    }
    let counted: Vec<&Entry> = plan.to_commit.iter().map(|row| &row.entry).collect();
    let totals = Totals::of(counted.iter().copied()).ok()?;
    let count = |kind| counted.iter().filter(|entry| entry.kind == kind).count();
    let with_problems: Vec<&PreviewRow> = preview_rows
        .iter()
        .filter(|row| !row.reasons.is_empty())
        .collect();
    let preview = Preview {
        skipped_until: (mapping.first_row > 0)
            .then(|| rows.first().map(|row| row.line))
            .flatten(),
        readable: readable.len(),
        duplicates: plan.states.iter().filter(|state| !state.is_new()).count(),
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
        fingerprint: plan.fingerprint,
    };
    Some((preview, readable))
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
        Problem::Reference(ReferenceError::TooLong) => {
            return format!(
                "Beleg-Nr. länger als {} Zeichen. Die Spalte für die Beleg-Nr. prüfen.",
                Reference::MAX_CHARS
            );
        }
        // Whitespace is made spaces when the cell is read.
        Problem::Reference(ReferenceError::Control) => "Beleg-Nr. enthält Steuerzeichen.",
    }
    .to_owned()
}

/// Groups the digits of a count the German way, such as `5.000`.
fn note_message(note: &Note) -> String {
    match note {
        Note::DateFormula => "Datum aus einer Formel.".to_owned(),
        Note::AmountFormula => "Betrag aus einer Formel.".to_owned(),
        Note::Rounded(decimal) => format!(
            "Betrag auf Cent gerundet, in der Datei steht {}.",
            amount::format_stored(decimal)
        ),
    }
}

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

/// Whether the table came from pasted text, a CSV file or a sheet of an
/// ODS file.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Origin {
    Text,
    File,
    Sheet,
}

/// Why the text or file can't be read as a table, and what helps.
fn table_message(error: TableError, origin: Origin) -> String {
    let (thing, split, check) = match origin {
        Origin::Text => (
            "Der Text",
            "Die Tabelle in mehreren Teilen einfügen.",
            "Den Text prüfen oder ein anderes Trennzeichen wählen.",
        ),
        Origin::File => (
            "Die Datei",
            "Die Tabelle auf mehrere Dateien aufteilen.",
            "Die Datei prüfen oder ein anderes Trennzeichen wählen.",
        ),
        Origin::Sheet => (
            "Die Datei",
            "Die Tabelle auf mehrere Tabellenblätter oder Dateien aufteilen.",
            "Das Tabellenblatt prüfen.",
        ),
    };
    match error {
        TableError::Empty => match origin {
            Origin::Text => "Keine Tabelle eingefügt. Zellen in der Tabellenkalkulation markieren, kopieren und hier einfügen.".to_owned(),
            Origin::File => "Die Datei enthält keine Zeilen.".to_owned(),
            Origin::Sheet => "Das Tabellenblatt ist leer.".to_owned(),
        },
        TableError::TooLarge { limit } => format!(
            "{thing} ist größer als {} MiB. {split}",
            count_text(limit / (1024 * 1024))
        ),
        TableError::TooManyRows { line, limit } => format!(
            "Mehr als {} Zeilen, die letzte gelesene endet vor Zeile {line}. {split}",
            count_text(limit)
        ),
        TableError::TooManyColumns { line, limit } => format!(
            "Zeile {line} hat mehr als {} Spalten. {check}",
            count_text(limit)
        ),
        TableError::CellTooLong {
            line,
            column,
            limit,
        } => format!(
            "In Zeile {line}, Spalte {column} stehen mehr als {} Zeichen. {check}",
            count_text(limit)
        ),
        TableError::UnclosedQuote { line } => {
            format!("Das Anführungszeichen in Zeile {line} wird nirgends geschlossen. {check}")
        }
        TableError::TextAfterQuote { line } => format!(
            "In Zeile {line} folgt auf ein schließendes Anführungszeichen weiterer Text. {check}"
        ),
        TableError::Nul { line } => {
            format!("Zeile {line} enthält ein Nullzeichen, das in keiner Tabelle vorkommt.")
        }
        TableError::Utf16 => {
            "Die Datei ist in UTF-16 gespeichert, wie „Unicode-Text“ aus Excel. In der Tabellenkalkulation als „CSV UTF-8“ speichern.".to_owned()
        }
        TableError::NotUtf8 { line } => format!(
            "Zeile {line} ist nicht in UTF-8 geschrieben. Viele Banken und ältere Programme speichern Windows-1252: diesen Zeichensatz wählen."
        ),
        TableError::NotWindows1252 { line } => format!(
            "Zeile {line} enthält ein Byte, das in Windows-1252 kein Zeichen ist. Den Zeichensatz UTF-8 wählen."
        ),
        TableError::LooksLikeUtf8 => {
            "Die Datei ist in UTF-8 geschrieben; als Windows-1252 gelesen wären Umlaute verfälscht. Den Zeichensatz UTF-8 wählen.".to_owned()
        }
        // ZIP archives are read as ODS files before they get here, so
        // this is an old Excel file.
        TableError::Spreadsheet => {
            "Das ist eine Excel-Datei im alten Format (XLS). In Excel oder LibreOffice „Speichern unter“ wählen und das Format ODS oder CSV.".to_owned()
        }
    }
}

/// Why a file can't be read as an ODS file, and what helps.
fn ods_message(error: OdsError) -> String {
    match error {
        OdsError::TooLarge { limit } => table_message(TableError::TooLarge { limit }, Origin::File),
        OdsError::Damaged => "Die Datei lässt sich nicht als ODS-Tabelle lesen; vielleicht ist sie beschädigt. In LibreOffice öffnen und erneut speichern oder als CSV speichern.".to_owned(),
        OdsError::Encrypted => "Die Datei ist mit einem Passwort geschützt. In LibreOffice „Speichern unter“ wählen, „Mit Passwort speichern“ abwählen und die neue Datei wählen.".to_owned(),
        OdsError::Xlsx => "Das ist eine Excel-Datei (XLSX). In Excel oder LibreOffice „Speichern unter“ wählen und das Format ODS oder CSV.".to_owned(),
        OdsError::OtherDocument => "Das ist keine Tabelle, sondern ein anderes Dokument oder ein ZIP-Archiv. Eine CSV- oder ODS-Datei wählen.".to_owned(),
        OdsError::Oversized => "Die Datei enthält zu viel, um sie hier zu lesen. Nur das nötige Tabellenblatt in einer eigenen Datei speichern.".to_owned(),
    }
}

/// The sheet select of an ODS file with more than one sheet.
fn sheet_field(workbook: &Workbook, error: Option<String>) -> SelectField {
    SelectField {
        id: "sheet",
        label: "Tabellenblatt",
        help: Some("Gelesen wird ein Tabellenblatt der Datei.".to_owned()),
        options: workbook
            .sheets
            .iter()
            .enumerate()
            .map(|(index, name)| {
                Opt::new(
                    (index + 1).to_string(),
                    name.clone(),
                    index == workbook.sheet,
                )
            })
            .collect(),
        error,
    }
}

/// Whether choosing the other character set may help with `error`.
fn is_encoding_error(error: TableError) -> bool {
    matches!(
        error,
        TableError::NotUtf8 { .. } | TableError::NotWindows1252 { .. } | TableError::LooksLikeUtf8
    )
}

/// An uploaded file as the page shows it and carries it back.
struct FileView {
    name: String,
    size: String,
    /// The file's bytes in base64.
    copy: String,
}

fn file_view(file: &Upload) -> FileView {
    FileView {
        name: file.name.as_str().to_owned(),
        size: format!("{} Bytes", count_text(file.bytes.len())),
        copy: BASE64.encode(&file.bytes),
    }
}

fn encoding_field(encoding: Encoding, error: Option<String>) -> SelectField {
    SelectField {
        id: "encoding",
        label: "Zeichensatz",
        help: Some("Wie die Datei Umlaute und das Euro-Zeichen speichert. Passt der gewählte nicht, sagt die Vorschau das, statt Buchstaben zu verfälschen.".to_owned()),
        options: vec![
            Opt::new("utf-8", "UTF-8, heute üblich", encoding == Encoding::Utf8),
            Opt::new(
                "windows-1252",
                "Windows-1252, oft bei Banken und älteren Programmen",
                encoding == Encoding::Windows1252,
            ),
        ],
        error,
    }
}

#[derive(Template)]
#[template(path = "entries_import.html")]
struct ImportPage {
    shell: Shell,
    year: TaxYear,
    action: String,
    list_url: String,
    batch: BatchId,
    text: String,
    /// Whether text or a file was sent, so the delimiter can be chosen.
    sent: bool,
    /// The file the table is read from, carried back with the form.
    file: Option<FileView>,
    file_error: Option<String>,
    /// The character set, for a CSV file.
    encoding: Option<SelectField>,
    /// The file is a spreadsheet document (ODS), which has no character
    /// set or delimiter to choose.
    spreadsheet: bool,
    /// The sheet, for an ODS file with more than one.
    sheet: Option<SelectField>,
    /// Rows with text of that sheet that are hidden or filtered out.
    hidden_rows: usize,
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
    /// A batch of this case already holds a table with the same content.
    same_content: Option<String>,
    /// "Zahlungen übernehmen" was refused because the preview had
    /// changed; this is the new one.
    stale: bool,
    /// "Zahlungen übernehmen" with nothing to take over.
    nothing_to_commit: bool,
}

impl ImportPage {
    fn file_limit_mib(&self) -> usize {
        Limits::FILE.max_bytes / (1024 * 1024)
    }

    /// The heading of the error summary: whether the table itself couldn't
    /// be read, or only no preview could be made from it.
    fn errors_title(&self) -> &'static str {
        if self.text_error.is_some()
            || self.file_error.is_some()
            || self.encoding_error().is_some()
            || self.sheet_error().is_some()
        {
            "Tabelle nicht lesbar"
        } else {
            "Keine Vorschau möglich"
        }
    }

    /// The label of the file field: a file may already be chosen.
    fn file_label(&self) -> &'static str {
        if self.file.is_some() {
            "Andere Datei wählen"
        } else {
            "Oder eine Datei wählen"
        }
    }

    fn encoding_error(&self) -> Option<&str> {
        self.encoding.as_ref()?.error.as_deref()
    }

    fn sheet_error(&self) -> Option<&str> {
        self.sheet.as_ref()?.error.as_deref()
    }

    fn has_errors(&self) -> bool {
        self.text_error.is_some()
            || self.file_error.is_some()
            || self.encoding_error().is_some()
            || self.sheet_error().is_some()
            || self.errors.any()
            || self.format_error.is_some()
            || self.nothing_to_commit
    }
}

fn empty_page(shell: Shell, case: &Case, year: TaxYear, batch: BatchId) -> ImportPage {
    ImportPage {
        shell: shell.with_case(case),
        year,
        action: url(case.id),
        list_url: list_url(case.id),
        batch,
        text: String::new(),
        sent: false,
        file: None,
        file_error: None,
        encoding: None,
        spreadsheet: false,
        sheet: None,
        hidden_rows: 0,
        delimiter: Vec::new(),
        delimiter_used: None,
        text_error: None,
        settings: None,
        errors: MappingErrors::default(),
        format_error: None,
        renewed: false,
        reversed_by_sign: None,
        preview: None,
        same_content: None,
        stale: false,
        nothing_to_commit: false,
    }
}

pub(super) async fn form(
    State(state): State<AppState>,
    viewer: Viewer,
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
    let batch = match imports::new_id(&state.pool).await {
        Ok(batch) => batch,
        Err(err) => return database_error(&err),
    };
    render_with_status(
        StatusCode::OK,
        &empty_page(Shell::new(Nav::Entries, &viewer, &uri), &case, year, batch),
    )
}

/// Shows the preview of the pasted text with the chosen settings, or
/// takes the previewed payments over.
pub(super) async fn submit(
    State(state): State<AppState>,
    viewer: Viewer,
    uri: Uri,
    Path(case): Path<String>,
    multipart: Result<Multipart, MultipartRejection>,
) -> Response {
    let case = match super::load_case(&state, &case).await {
        Ok(case) => case,
        Err(response) => return response,
    };
    let Some(year) = case.tax_year else {
        return Redirect::to(&list_url(case.id)).into_response();
    };
    let shell = Shell::new(Nav::Entries, &viewer, &uri);
    let Ok(multipart) = multipart else {
        return bad_request();
    };
    let mut form = match ImportForm::read(multipart).await {
        Ok(form) => form,
        Err(FormError::TooLarge) => {
            let batch = match imports::new_id(&state.pool).await {
                Ok(batch) => batch,
                Err(err) => return database_error(&err),
            };
            // Text and file are gone; say why, with the limits.
            let page = ImportPage {
                text_error: Some(format!(
                    "Zu viel auf einmal gesendet. Möglich sind höchstens {} MiB Text oder eine Datei bis {} MiB.",
                    Limits::PASTE.max_bytes / (1024 * 1024),
                    Limits::FILE.max_bytes / (1024 * 1024),
                )),
                ..empty_page(shell, &case, year, batch)
            };
            return render_with_status(StatusCode::PAYLOAD_TOO_LARGE, &page);
        }
        Err(FormError::Invalid) => return bad_request(),
    };
    let Some(input) = form.input() else {
        return bad_request();
    };
    let sent_batch = form.batch.as_deref().and_then(BatchId::parse);
    let batch = match (sent_batch, form.commit) {
        (Some(batch), _) => batch,
        // Taking over needs the id the form was shown with.
        (None, true) => return bad_request(),
        (None, false) => match imports::new_id(&state.pool).await {
            Ok(batch) => batch,
            Err(err) => return database_error(&err),
        },
    };
    if form.commit {
        // Checked first: once stored, its own rows read as duplicates, so
        // the preview would seem changed.
        match imports::get(&state.pool, state.tenant, case.id, batch).await {
            Ok(Some(_)) => return show_batch(&state, shell, &case, batch, true).await,
            Ok(None) => {}
            Err(err) => return database_error(&err),
        }
    }
    let current = match entries::list(&state.pool, state.tenant, case.id).await {
        Ok(current) => current,
        Err(err) => return database_error(&err),
    };
    let Some(mut built) = build(&form, &input, shell.clone(), &case, year, batch, &current) else {
        return internal_error();
    };
    if form.commit {
        match commit(&state, &case, &form, &mut built).await {
            Ok(Committed::Stored) => {
                return Redirect::to(&batch_url(case.id, batch)).into_response();
            }
            Ok(Committed::AlreadyStored) => {
                return show_batch(&state, shell, &case, batch, true).await;
            }
            Ok(Committed::OtherCase) => return bad_request(),
            Ok(Committed::NotNow) => {}
            Ok(Committed::Changed) => {
                // Show what the entries stored meanwhile make of the rows.
                let current = match entries::list(&state.pool, state.tenant, case.id).await {
                    Ok(current) => current,
                    Err(err) => return database_error(&err),
                };
                let Some(rebuilt) = build(&form, &input, shell, &case, year, batch, &current)
                else {
                    return internal_error();
                };
                built = Built {
                    page: ImportPage {
                        stale: true,
                        ..rebuilt.page
                    },
                    ..rebuilt
                };
            }
            Err(err) => return database_error(&err),
        }
    }
    if let Some(ready) = &built.ready {
        match imports::find_by_content(&state.pool, state.tenant, case.id, &ready.content_hash)
            .await
        {
            Ok(found) => built.page.same_content = found.map(|found| batch_url(case.id, found)),
            Err(err) => return database_error(&err),
        }
    }
    let page = built.page;
    let status = if page.has_errors() {
        StatusCode::UNPROCESSABLE_ENTITY
    } else if page.stale {
        StatusCode::CONFLICT
    } else {
        StatusCode::OK
    };
    render_with_status(status, &page)
}

fn bad_request() -> Response {
    (StatusCode::BAD_REQUEST, "Ungültige Anfrage.").into_response()
}

/// What came of "Zahlungen übernehmen".
enum Committed {
    Stored,
    AlreadyStored,
    OtherCase,
    /// Not stored, and the page says why: it has errors, or the preview
    /// changed since it was shown, or there is nothing to take over.
    NotNow,
    /// Not stored because the stored entries changed since the page was
    /// built.
    Changed,
}

async fn commit(
    state: &AppState,
    case: &Case,
    form: &ImportForm,
    built: &mut Built,
) -> Result<Committed, sqlx::Error> {
    let (Some(ready), Some(preview)) = (&built.ready, &built.page.preview) else {
        return Ok(Committed::NotNow);
    };
    if form.previewed.as_deref() != Some(preview.fingerprint.as_str()) {
        built.page.stale = true;
        return Ok(Committed::NotNow);
    }
    if preview.commit_count() == 0 {
        built.page.nothing_to_commit = true;
        return Ok(Committed::NotNow);
    }
    let batch = NewBatch {
        id: built.page.batch,
        source: ready.source.clone(),
        content_sha256: ready.content_hash,
        mapping: &ready.record,
    };
    let previewed = &preview.fingerprint;
    let stored = imports::store(&state.pool, state.tenant, case.id, &batch, |current| {
        let plan = plan(&ready.readable, current, &form.include);
        (plan.fingerprint == *previewed).then_some(plan.to_commit)
    })
    .await?;
    Ok(match stored {
        Stored::Yes(_) => Committed::Stored,
        Stored::AlreadyStored => Committed::AlreadyStored,
        Stored::OtherCase => Committed::OtherCase,
        Stored::Changed => Committed::Changed,
    })
}

/// The page for a sent form and, if it shows a preview, what taking it
/// over needs.
struct Built {
    page: ImportPage,
    ready: Option<Ready>,
}

/// What storing a previewed table needs besides the form.
struct Ready {
    /// The rows that read as payments of the tax year.
    readable: Vec<Imported>,
    record: Vec<(&'static str, String)>,
    content_hash: [u8; 32],
    source: Source,
}

/// The page for the sent form, or `None` if the payments add up to more
/// than any amount can hold.
fn build(
    form: &ImportForm,
    input: &Input,
    shell: Shell,
    case: &Case,
    year: TaxYear,
    batch: BatchId,
    current: &[Current],
) -> Option<Built> {
    let choice = DelimiterChoice::parse(form.delimiter.as_deref());
    let mut page = ImportPage {
        sent: true,
        ..empty_page(shell, case, year, batch)
    };
    // The sheet read, for an ODS file, with its index and name, and the
    // lines of its hidden rows.
    let mut sheet = None;
    let mut hidden = HashSet::new();
    let (parsed, source) = match input {
        Input::Both => {
            page.text = form.text.clone();
            page.file_error = Some(
                "Entweder Text einfügen oder eine Datei wählen, nicht beides. Für die Datei das Textfeld leeren und die Datei erneut wählen."
                    .to_owned(),
            );
            page.sent = false;
            return Some(Built { page, ready: None });
        }
        Input::Text => {
            page.text = form.text.clone();
            let parsed = match choice {
                DelimiterChoice::Detect => table::parse(&form.text, Limits::PASTE),
                DelimiterChoice::Fixed(delimiter) => {
                    table::parse_with(&form.text, delimiter, Limits::PASTE)
                }
            };
            (parsed, Source::Paste)
        }
        Input::File(file) if ods::is_archive(&file.bytes) => {
            // A newly chosen file starts with its default sheet.
            let chosen = if file.new { None } else { form.sheet() };
            let workbook = match ods::read(&file.bytes, chosen, Limits::FILE) {
                Ok(workbook) => workbook,
                // Nothing to choose in it: don't carry it back.
                Err(error) => {
                    page.file_error = Some(ods_message(error));
                    page.sent = false;
                    return Some(Built { page, ready: None });
                }
            };
            page.spreadsheet = true;
            page.hidden_rows = workbook.hidden_lines.len();
            hidden = workbook.hidden_lines.iter().copied().collect();
            page.file = Some(file_view(file));
            let error = workbook
                .table
                .as_ref()
                .err()
                .map(|&error| table_message(error, Origin::Sheet));
            if workbook.sheets.len() > 1 {
                page.sheet = Some(sheet_field(&workbook, error));
            } else {
                page.file_error = error;
            }
            sheet = Some((workbook.sheet, workbook.sheets[workbook.sheet].clone()));
            (
                workbook.table,
                Source::Ods(SourceFile::new(file.name.clone(), &file.bytes)),
            )
        }
        Input::File(file) => {
            let encoding = form.encoding();
            let parsed = match choice {
                DelimiterChoice::Detect => table::parse_file(&file.bytes, encoding, Limits::FILE),
                DelimiterChoice::Fixed(delimiter) => {
                    table::parse_file_with(&file.bytes, encoding, delimiter, Limits::FILE)
                }
            };
            let mut encoding_error = None;
            match parsed {
                // Nothing to read again in it: don't carry it back.
                Err(error @ (TableError::TooLarge { .. } | TableError::Spreadsheet)) => {
                    page.file_error = Some(table_message(error, Origin::File));
                    page.sent = false;
                    return Some(Built { page, ready: None });
                }
                Err(error) if is_encoding_error(error) => {
                    encoding_error = Some(table_message(error, Origin::File));
                }
                Err(error) => page.file_error = Some(table_message(error, Origin::File)),
                Ok(_) => {}
            }
            page.encoding = Some(encoding_field(encoding, encoding_error));
            page.file = Some(file_view(file));
            (
                parsed,
                Source::Csv(SourceFile::new(file.name.clone(), &file.bytes)),
            )
        }
    };
    let table = match parsed {
        Ok(table) => table,
        Err(error) => {
            page.delimiter = delimiter_options(choice, None);
            if source == Source::Paste {
                page.text_error = Some(table_message(error, Origin::Text));
            }
            return Some(Built { page, ready: None });
        }
    };
    page.delimiter = delimiter_options(choice, Some(table.delimiter));
    page.delimiter_used = Some(delimiter_name(table.delimiter));
    // A newly chosen file is another table, even with the same columns.
    let new_file = matches!(input, Input::File(file) if file.new);
    let signature = signature(&table, sheet.as_ref().map(|&(index, _)| index));
    let same_table = !new_file && form.mapped.as_deref() == Some(signature.as_str());
    let choices = if same_table {
        Choices::sent(form, &table)
    } else {
        page.renewed = form.mapped.is_some() && !new_file;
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
    let mut ready = None;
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
            Ok(readings) => {
                let (preview, readable) = preview(
                    case.id,
                    &table,
                    &mapping,
                    readings,
                    year,
                    current,
                    &form.include,
                )?;
                let mut preview = preview;
                for row in &mut preview.rows {
                    if hidden.contains(&row.line) {
                        row.notes
                            .insert(0, "In der Tabelle ausgeblendet.".to_owned());
                    }
                }
                page.preview = Some(preview);
                let mut record = mapping.record(&table);
                if let Some((_, name)) = &sheet {
                    record.push(("sheet", name.clone()));
                }
                ready = Some(Ready {
                    readable,
                    record,
                    content_hash: table.content_hash(),
                    source,
                });
            }
        },
    }
    page.settings = Some(settings(&table, signature, &choices, &page.errors));
    Some(Built { page, ready })
}

#[derive(Template)]
#[template(path = "import_batch.html")]
struct BatchPage {
    shell: Shell,
    list_url: String,
    import_url: String,
    /// The name of the file the payments came from, if any.
    file_name: Option<String>,
    count: usize,
    /// The same form was sent again; nothing more was stored.
    repeated: bool,
    receipts: String,
    expenses: String,
    receipt_count: usize,
    expense_count: usize,
}

/// What a stored batch took over.
pub(super) async fn batch(
    State(state): State<AppState>,
    viewer: Viewer,
    uri: Uri,
    Path((case, batch)): Path<(String, String)>,
) -> Response {
    let case = match super::load_case(&state, &case).await {
        Ok(case) => case,
        Err(response) => return response,
    };
    let Some(batch) = BatchId::parse(&batch) else {
        return not_found().await;
    };
    show_batch(
        &state,
        Shell::new(Nav::Entries, &viewer, &uri),
        &case,
        batch,
        false,
    )
    .await
}

async fn show_batch(
    state: &AppState,
    shell: Shell,
    case: &Case,
    batch: BatchId,
    repeated: bool,
) -> Response {
    let stored = match imports::get(&state.pool, state.tenant, case.id, batch).await {
        Ok(Some(stored)) => stored,
        Ok(None) => return not_found().await,
        Err(err) => return database_error(&err),
    };
    let entries: Vec<&Entry> = stored.entries.iter().map(|row| &row.entry).collect();
    let Ok(totals) = Totals::of(entries.iter().copied()) else {
        return internal_error();
    };
    let count = |kind| entries.iter().filter(|entry| entry.kind == kind).count();
    render(&BatchPage {
        shell: shell.with_case(case),
        list_url: list_url(case.id),
        import_url: url(case.id),
        file_name: stored
            .source
            .file()
            .map(|file| file.name.as_str().to_owned()),
        count: entries.len(),
        repeated,
        receipts: german::format_amount(totals.receipts),
        expenses: german::format_amount(totals.expenses),
        receipt_count: count(EntryKind::Receipt),
        expense_count: count(EntryKind::Expense),
    })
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
        ImportForm::from_pairs(
            pairs
                .iter()
                .map(|&(key, value)| (key.to_owned(), value.to_owned()))
                .collect(),
        )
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
        assert_eq!(signature(&tab, None), "tab:2");
        assert_eq!(signature(&tab, Some(1)), "sheet-2:2");
        assert_eq!(signature(&table("a;b;c\n"), None), "semicolon:3");
        let single = table::parse_with("a\tb\n", None, Limits::PASTE).unwrap();
        assert_eq!(signature(&single, None), "none:1");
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
            Problem::Reference(ReferenceError::TooLong),
            Problem::Reference(ReferenceError::Control),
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
            table_message(
                TableError::TooLarge {
                    limit: limits.max_bytes
                },
                Origin::Text
            )
            .contains("größer als 1 MiB")
        );
        assert!(
            table_message(
                TableError::TooManyRows {
                    line: 5001,
                    limit: limits.max_rows
                },
                Origin::Text
            )
            .contains("Mehr als 5.000 Zeilen")
        );
        assert!(
            table_message(
                TableError::CellTooLong {
                    line: 2,
                    column: 3,
                    limit: limits.max_cell_chars
                },
                Origin::Text
            )
            .contains("Zeile 2, Spalte 3 stehen mehr als 1.000 Zeichen")
        );
    }

    #[test]
    fn file_messages_name_the_file_limit_and_what_helps() {
        let too_large = table_message(
            TableError::TooLarge {
                limit: Limits::FILE.max_bytes,
            },
            Origin::File,
        );
        assert!(too_large.starts_with("Die Datei ist größer als 10 MiB."));
        assert_eq!(
            table_message(TableError::Empty, Origin::File),
            "Die Datei enthält keine Zeilen."
        );
        for error in [
            TableError::NotUtf8 { line: 3 },
            TableError::NotWindows1252 { line: 3 },
            TableError::LooksLikeUtf8,
        ] {
            assert!(is_encoding_error(error));
            assert!(table_message(error, Origin::File).contains("Zeichensatz"));
        }
        assert!(!is_encoding_error(TableError::Utf16));
        assert!(table_message(TableError::Utf16, Origin::File).contains("CSV UTF-8"));
    }

    #[test]
    fn the_fingerprint_covers_values_states_and_ticks() {
        use crate::domain::entry::PaymentAmount;
        use crate::domain::money::Eur;
        use crate::persistence::entries::Version;

        let entry = |cents, description| Entry {
            reference: None,
            kind: EntryKind::Expense,
            paid_on: jiff::civil::date(2026, 3, 1),
            amount: PaymentAmount::new(Eur::from_cents(cents)).unwrap(),
            description: Some(Description::parse(description).unwrap()),
        };
        let rows = vec![
            Imported {
                line: 2,
                entry: entry(4_990, "Software"),
            },
            Imported {
                line: 3,
                entry: entry(1_000, "Porto"),
            },
        ];
        let stored = |cancelled| Current {
            id: EntryId::parse("0195f0a0-0000-7000-8000-000000000001").unwrap(),
            version: Version {
                number: 1,
                entry: entry(4_990, "software"),
                cancelled,
            },
        };
        let none = HashSet::new();
        let fresh = plan(&rows, &[], &none);
        assert_eq!(fresh.to_commit, rows);
        assert_eq!(plan(&rows, &[], &none).fingerprint, fresh.fingerprint);

        let duplicate = plan(&rows, &[stored(false)], &none);
        assert_eq!(duplicate.to_commit, rows[1..]);
        assert_ne!(duplicate.fingerprint, fresh.fingerprint);

        let ticked = plan(&rows, &[stored(false)], &HashSet::from([2]));
        assert_eq!(ticked.to_commit, rows);
        assert_ne!(ticked.fingerprint, duplicate.fingerprint);
        assert_ne!(ticked.fingerprint, fresh.fingerprint);

        // Ticking a new row changes nothing; a cancelled entry is no match.
        assert_eq!(
            plan(&rows, &[], &HashSet::from([3])).fingerprint,
            fresh.fingerprint
        );
        assert_eq!(
            plan(&rows, &[stored(true)], &none).fingerprint,
            fresh.fingerprint
        );

        let mut changed = rows.clone();
        changed[1].entry = entry(1_001, "Porto");
        assert_ne!(plan(&changed, &[], &none).fingerprint, fresh.fingerprint);
    }

    #[test]
    fn repeated_and_unknown_fields_are_read_as_a_browser_sends_them() {
        let sent = form(&[
            ("include", "4"),
            ("include", "x"),
            ("include", "7"),
            ("action", "commit"),
            ("date", "1"),
            ("date", "2"),
            ("surprise", "ignored"),
        ]);
        assert_eq!(sent.include, HashSet::from([4, 7]));
        assert!(sent.commit);
        assert_eq!(sent.date.as_deref(), Some("2"));
        assert!(!form(&[("action", "preview")]).commit);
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

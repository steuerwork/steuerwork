//! Reading pasted or uploaded delimited text into a table of text cells.
//!
//! Spreadsheets put tab-separated text on the clipboard, and CSV exports
//! use semicolons (German) or commas (English). Both are read here with
//! RFC 4180 quoting into rows of untouched cell text. Nothing is
//! interpreted: amounts, dates and descriptions stay text until the column
//! mapping reads them.
//!
//! The reader is written for untrusted input. Every size is bounded by
//! [`Limits`], it stops at the first exceeded bound, it takes time linear
//! in the input, and it refuses rather than guesses where the structure is
//! broken. It is an own small state machine rather than a CSV crate
//! because it needs delimiter detection, source lines per row and these
//! bounds, which would otherwise be bolted around a general parser.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;

use sha2::{Digest, Sha256};

/// The character that separates cells within a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Delimiter {
    /// What spreadsheets put on the clipboard.
    Tab,
    /// German CSV exports, where the comma is the decimal separator.
    Semicolon,
    /// English CSV exports.
    Comma,
}

impl Delimiter {
    /// Every delimiter, in the order that wins a tie during detection.
    ///
    /// A tab or semicolon file with German amounts such as `12,50` splits
    /// just as evenly at commas, so the comma must lose a tie.
    pub const ALL: [Self; 3] = [Self::Tab, Self::Semicolon, Self::Comma];

    fn char(self) -> char {
        match self {
            Self::Tab => '\t',
            Self::Semicolon => ';',
            Self::Comma => ',',
        }
    }
}

/// Upper bounds for one paste or file.
///
/// Proposed values from the import design; measure with real exports
/// before relying on them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Size of the text or file in bytes.
    pub max_bytes: usize,
    /// Rows that hold any text; blank lines don't count.
    pub max_rows: usize,
    /// Cells in any one row.
    pub max_columns: usize,
    /// Characters (Unicode scalar values) in any one cell.
    pub max_cell_chars: usize,
}

impl Limits {
    /// Text pasted into a form.
    pub const PASTE: Self = Self {
        max_bytes: 1024 * 1024,
        ..Self::FILE
    };

    /// An uploaded file.
    pub const FILE: Self = Self {
        max_bytes: 10 * 1024 * 1024,
        max_rows: 5_000,
        max_columns: 50,
        max_cell_chars: 1_000,
    };
}

/// One source row that holds any text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The 1-based line of the source on which this row starts. A quoted
    /// cell with line breaks makes a row span several lines. In a
    /// spreadsheet document, the row number.
    pub line: usize,
    /// The cells, as written, without surrounding quotes. A line break
    /// inside a quoted cell is always `\n`. Rows may differ in length.
    /// In a spreadsheet document, the text each cell shows.
    pub cells: Vec<String>,
    /// What a spreadsheet document keeps behind the text of some cells,
    /// in ascending columns. Empty for text, which has only its cells.
    pub values: Vec<CellValue>,
}

impl Row {
    /// The value a spreadsheet document stores in this cell, if any.
    pub fn value(&self, column: usize) -> Option<&Value> {
        self.cell_value(column)?.value.as_ref()
    }

    /// Whether the cell holds a formula, whose stored result it shows.
    pub fn is_formula(&self, column: usize) -> bool {
        self.cell_value(column).is_some_and(|value| value.formula)
    }

    fn cell_value(&self, column: usize) -> Option<&CellValue> {
        self.values
            .binary_search_by_key(&column, |value| value.column)
            .ok()
            .map(|index| &self.values[index])
    }
}

/// What a spreadsheet document keeps behind the text of one cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellValue {
    /// The 0-based column of the cell.
    pub column: usize,
    /// The typed value, for the types that amounts and dates come in.
    pub value: Option<Value>,
    /// The cell holds a formula. Its value and text are the result the
    /// document stored; nothing is recalculated.
    pub formula: bool,
}

/// A typed value a spreadsheet document stores behind a cell's text,
/// which may show it rounded or in any format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// A number, as exact decimal text: an optional `-`, digits, and
    /// optionally a `.` and more digits, such as `-1234.5`. Never read
    /// through floating point.
    Number {
        decimal: String,
        /// The currency a currency cell names, such as `EUR`.
        currency: Option<String>,
    },
    Date(jiff::civil::Date),
}

/// The rows read from one paste or file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    /// The delimiter used, or `None` if every row is a single cell.
    pub delimiter: Option<Delimiter>,
    /// The rows in source order. Blank lines are left out.
    pub rows: Vec<Row>,
}

impl Table {
    /// A SHA-256 hash of what the table says, so the same records pasted
    /// or uploaded again can be recognised. Cells count without
    /// surrounding whitespace and rows without trailing empty cells, so
    /// the hash doesn't depend on the delimiter, quoting, line endings,
    /// blank lines or ragged row ends. Every cell is length-prefixed, so
    /// no cell text can imitate a cell boundary.
    pub fn content_hash(&self) -> [u8; 32] {
        let mut hasher = Sha256::new();
        for row in &self.rows {
            let cells: Vec<&str> = row.cells.iter().map(|cell| cell.trim()).collect();
            let used = cells
                .iter()
                .rposition(|cell| !cell.is_empty())
                .map_or(0, |last| last + 1);
            hasher.update((used as u64).to_le_bytes());
            for cell in &cells[..used] {
                hasher.update((cell.len() as u64).to_le_bytes());
                hasher.update(cell.as_bytes());
            }
        }
        hasher.finalize().into()
    }
}

/// Why a text could not be read as a table. Lines are 1-based.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableError {
    /// Nothing but blank lines.
    Empty,
    /// More bytes than [`Limits::max_bytes`].
    TooLarge { limit: usize },
    /// More rows with text than [`Limits::max_rows`].
    TooManyRows { line: usize, limit: usize },
    /// A row with more cells than [`Limits::max_columns`].
    TooManyColumns { line: usize, limit: usize },
    /// A cell (1-based `column`) longer than [`Limits::max_cell_chars`].
    CellTooLong {
        line: usize,
        column: usize,
        limit: usize,
    },
    /// A quoted cell that opens on this line and never closes.
    UnclosedQuote { line: usize },
    /// Something other than a delimiter or line break after a closing
    /// quote, as in `"a"b`.
    TextAfterQuote { line: usize },
    /// A NUL character, which no text export contains.
    Nul { line: usize },
    /// A file in UTF-16, as some spreadsheets write "Unicode text".
    Utf16,
    /// A file read as UTF-8 that is not UTF-8, for example Windows-1252.
    NotUtf8 { line: usize },
    /// A file read as Windows-1252 with a byte that Windows-1252 leaves
    /// undefined.
    NotWindows1252 { line: usize },
    /// A file read as Windows-1252 that is valid UTF-8 with characters
    /// beyond ASCII, so reading it as Windows-1252 would garble them.
    LooksLikeUtf8,
    /// A spreadsheet document rather than text: a ZIP archive, as ODS and
    /// XLSX files are, or an old binary Excel file.
    Spreadsheet,
}

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "no rows"),
            Self::TooLarge { limit } => write!(f, "more than {limit} bytes"),
            Self::TooManyRows { line, limit } => {
                write!(f, "line {line}: more than {limit} rows")
            }
            Self::TooManyColumns { line, limit } => {
                write!(f, "line {line}: more than {limit} cells")
            }
            Self::CellTooLong {
                line,
                column,
                limit,
            } => write!(
                f,
                "line {line}, column {column}: more than {limit} characters"
            ),
            Self::UnclosedQuote { line } => write!(f, "line {line}: quote never closed"),
            Self::TextAfterQuote { line } => write!(f, "line {line}: text after closing quote"),
            Self::Nul { line } => write!(f, "line {line}: NUL character"),
            Self::Utf16 => write!(f, "UTF-16 instead of UTF-8"),
            Self::NotUtf8 { line } => write!(f, "line {line}: not UTF-8"),
            Self::NotWindows1252 { line } => write!(f, "line {line}: not Windows-1252"),
            Self::LooksLikeUtf8 => write!(f, "UTF-8 read as Windows-1252"),
            Self::Spreadsheet => write!(f, "a spreadsheet document, not text"),
        }
    }
}

impl std::error::Error for TableError {}

/// The character encoding of an uploaded file, as chosen by the user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    /// Today's default, with or without a byte order mark.
    #[default]
    Utf8,
    /// What many German banks and older Windows programs still export.
    Windows1252,
}

/// Checks the size of an uploaded file and reads it as text in the
/// encoding the user chose, without a byte order mark.
///
/// The encoding is never guessed, because a wrong guess would change
/// descriptions without any visible error. A file that doesn't fit the
/// chosen encoding is refused instead, and so is UTF-16 in either case.
/// So are spreadsheet documents, recognised by their first bytes, which
/// would otherwise fail somewhere inside with a confusing reason.
pub fn decode(
    bytes: &[u8],
    encoding: Encoding,
    limits: Limits,
) -> Result<Cow<'_, str>, TableError> {
    if bytes.len() > limits.max_bytes {
        return Err(TableError::TooLarge {
            limit: limits.max_bytes,
        });
    }
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return Err(TableError::Utf16);
    }
    // A ZIP local file header (ODS, XLSX) or an OLE compound file (XLS).
    if bytes.starts_with(b"PK\x03\x04")
        || bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
    {
        return Err(TableError::Spreadsheet);
    }
    match encoding {
        Encoding::Utf8 => decode_utf8(bytes).map(Cow::Borrowed),
        Encoding::Windows1252 => decode_windows_1252(bytes).map(Cow::Owned),
    }
}

fn decode_utf8(bytes: &[u8]) -> Result<&str, TableError> {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    std::str::from_utf8(bytes).map_err(|error| TableError::NotUtf8 {
        line: line_of(bytes, error.valid_up_to()),
    })
}

fn decode_windows_1252(bytes: &[u8]) -> Result<String, TableError> {
    // Valid UTF-8 beyond ASCII practically never happens in a real
    // Windows-1252 text: "ü" would have to be written as "Ã¼".
    if !bytes.is_ascii() && std::str::from_utf8(bytes).is_ok() {
        return Err(TableError::LooksLikeUtf8);
    }
    bytes
        .iter()
        .enumerate()
        .map(|(offset, &byte)| {
            windows_1252_char(byte).ok_or_else(|| TableError::NotWindows1252 {
                line: line_of(bytes, offset),
            })
        })
        .collect()
}

/// The 1-based line on which the byte at `offset` lies.
fn line_of(bytes: &[u8], offset: usize) -> usize {
    1 + bytes[..offset]
        .iter()
        .filter(|&&byte| byte == b'\n')
        .count()
}

/// Windows-1252 as the WHATWG Encoding Standard defines it, except that
/// the five bytes it leaves undefined are refused rather than read as
/// control characters.
fn windows_1252_char(byte: u8) -> Option<char> {
    const HIGH: [Option<char>; 32] = [
        Some('€'),
        None,
        Some('‚'),
        Some('ƒ'),
        Some('„'),
        Some('…'),
        Some('†'),
        Some('‡'),
        Some('ˆ'),
        Some('‰'),
        Some('Š'),
        Some('‹'),
        Some('Œ'),
        None,
        Some('Ž'),
        None,
        None,
        Some('\u{2018}'),
        Some('\u{2019}'),
        Some('\u{201C}'),
        Some('\u{201D}'),
        Some('•'),
        Some('–'),
        Some('—'),
        Some('˜'),
        Some('™'),
        Some('š'),
        Some('›'),
        Some('œ'),
        None,
        Some('ž'),
        Some('Ÿ'),
    ];
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        // ASCII and the Latin-1 range map to the same code points.
        _ => Some(char::from(byte)),
    }
}

/// Reads text with the delimiter that splits the most rows into the same
/// number of cells.
///
/// Rows of other lengths, such as the account details some banks put
/// above the header, don't hurt the detection. A tie goes to the earlier
/// delimiter in [`Delimiter::ALL`]. If no delimiter splits any row, every
/// row is one cell.
pub fn parse(text: &str, limits: Limits) -> Result<Table, TableError> {
    check_size(text, limits)?;
    parse_unchecked(text, detect(text), limits)
}

/// Reads text with a delimiter chosen by the user, or as one cell per row
/// with `None`.
pub fn parse_with(
    text: &str,
    delimiter: Option<Delimiter>,
    limits: Limits,
) -> Result<Table, TableError> {
    check_size(text, limits)?;
    parse_unchecked(text, delimiter, limits)
}

/// Reads an uploaded file in the chosen encoding (see [`decode`]) with
/// the detected delimiter (see [`parse`]).
///
/// The byte limit applies to the file, not to the decoded text, which is
/// longer when Windows-1252 characters take two or three bytes in UTF-8.
pub fn parse_file(bytes: &[u8], encoding: Encoding, limits: Limits) -> Result<Table, TableError> {
    let text = decode(bytes, encoding, limits)?;
    parse_unchecked(&text, detect(&text), limits)
}

/// Reads an uploaded file like [`parse_file`], with a delimiter chosen by
/// the user (see [`parse_with`]).
pub fn parse_file_with(
    bytes: &[u8],
    encoding: Encoding,
    delimiter: Option<Delimiter>,
    limits: Limits,
) -> Result<Table, TableError> {
    let text = decode(bytes, encoding, limits)?;
    parse_unchecked(&text, delimiter, limits)
}

fn check_size(text: &str, limits: Limits) -> Result<(), TableError> {
    if text.len() > limits.max_bytes {
        return Err(TableError::TooLarge {
            limit: limits.max_bytes,
        });
    }
    Ok(())
}

fn parse_unchecked(
    text: &str,
    delimiter: Option<Delimiter>,
    limits: Limits,
) -> Result<Table, TableError> {
    let mut builder = Builder {
        limits,
        rows: Vec::new(),
        cells: Vec::new(),
    };
    scan(text, delimiter.map(Delimiter::char), &mut builder)?;
    if builder.rows.is_empty() {
        return Err(TableError::Empty);
    }
    Ok(Table {
        delimiter,
        rows: builder.rows,
    })
}

/// The delimiter that gives the most rows of one common length of at
/// least two cells.
///
/// Scans the whole text once per delimiter without keeping any cells. A
/// structural error ends a scan early; its rows so far still count, and
/// the real parse reports the error.
fn detect(text: &str) -> Option<Delimiter> {
    let mut best = None;
    let mut best_score = 0;
    for delimiter in Delimiter::ALL {
        let mut counter = Counter::default();
        if scan(text, Some(delimiter.char()), &mut counter).is_err() {
            // The parse that follows reports the error. The record it
            // broke off counts with the cells found so far, so that the
            // parse uses the delimiter under which the error happened.
            *counter.lengths.entry(counter.cells + 1).or_default() += 1;
        }
        let score = counter
            .lengths
            .iter()
            .filter(|&(&length, _)| length >= 2)
            .map(|(_, &rows)| rows)
            .max()
            .unwrap_or(0);
        if score > best_score {
            best = Some(delimiter);
            best_score = score;
        }
    }
    best
}

/// Receives the cells of each record as the scanner finds them.
trait Sink {
    /// A complete cell of the record that starts on `line`.
    fn cell(&mut self, line: usize, text: &str) -> Result<(), TableError>;
    /// The end of the record that starts on `line`.
    fn end_row(&mut self, line: usize) -> Result<(), TableError>;
}

/// Builds the table and enforces the row, column and cell bounds.
struct Builder {
    limits: Limits,
    rows: Vec<Row>,
    cells: Vec<String>,
}

impl Sink for Builder {
    fn cell(&mut self, line: usize, text: &str) -> Result<(), TableError> {
        let column = self.cells.len() + 1;
        if column > self.limits.max_columns {
            return Err(TableError::TooManyColumns {
                line,
                limit: self.limits.max_columns,
            });
        }
        if text.chars().count() > self.limits.max_cell_chars {
            return Err(TableError::CellTooLong {
                line,
                column,
                limit: self.limits.max_cell_chars,
            });
        }
        self.cells.push(text.to_owned());
        Ok(())
    }

    fn end_row(&mut self, line: usize) -> Result<(), TableError> {
        let cells = std::mem::take(&mut self.cells);
        if is_blank(&cells) {
            return Ok(());
        }
        if self.rows.len() == self.limits.max_rows {
            return Err(TableError::TooManyRows {
                line,
                limit: self.limits.max_rows,
            });
        }
        self.rows.push(Row {
            line,
            cells,
            values: Vec::new(),
        });
        Ok(())
    }
}

fn is_blank(cells: &[String]) -> bool {
    cells.iter().all(|cell| cell.trim().is_empty())
}

/// Counts how many rows with text have each length, for detection.
#[derive(Default)]
struct Counter {
    cells: usize,
    blank: bool,
    lengths: HashMap<usize, usize>,
}

impl Sink for Counter {
    fn cell(&mut self, _line: usize, text: &str) -> Result<(), TableError> {
        if self.cells == 0 {
            self.blank = true;
        }
        self.cells += 1;
        self.blank &= text.trim().is_empty();
        Ok(())
    }

    fn end_row(&mut self, _line: usize) -> Result<(), TableError> {
        if !self.blank {
            *self.lengths.entry(self.cells).or_default() += 1;
        }
        self.cells = 0;
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    /// Before the first character of a cell.
    CellStart,
    /// Inside a cell that didn't start with a quote.
    Unquoted,
    /// Inside a quoted cell.
    Quoted,
    /// Right after the quote that closed a quoted cell.
    AfterQuote,
}

/// Walks the text once and hands each cell and record end to `sink`.
fn scan(text: &str, delimiter: Option<char>, sink: &mut impl Sink) -> Result<(), TableError> {
    let mut chars = text.chars().peekable();
    let mut state = State::CellStart;
    let mut cell = String::new();
    let mut cells_in_record = 0_usize;
    let mut line = 1;
    let mut record_line = 1;
    let mut quote_line = 1;
    loop {
        let next = chars.next();
        if next == Some('\0') {
            return Err(TableError::Nul { line });
        }
        let is_break = matches!(next, Some('\n' | '\r'));
        if next == Some('\r') && chars.peek() == Some(&'\n') {
            chars.next();
        }
        match (state, next) {
            (State::Quoted, None) => return Err(TableError::UnclosedQuote { line: quote_line }),
            (State::Quoted, Some('"')) => {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cell.push('"');
                } else {
                    state = State::AfterQuote;
                }
            }
            (State::Quoted, Some(_)) if is_break => {
                line += 1;
                cell.push('\n');
            }
            (State::Quoted, Some(c)) => cell.push(c),
            (State::CellStart, Some('"')) => {
                state = State::Quoted;
                quote_line = line;
            }
            (State::CellStart, None) if cells_in_record == 0 => return Ok(()),
            (_, None) => {
                sink.cell(record_line, &cell)?;
                return sink.end_row(record_line);
            }
            (_, Some(c)) if Some(c) == delimiter => {
                sink.cell(record_line, &cell)?;
                cell.clear();
                cells_in_record += 1;
                state = State::CellStart;
            }
            (_, Some(_)) if is_break => {
                sink.cell(record_line, &cell)?;
                sink.end_row(record_line)?;
                cell.clear();
                cells_in_record = 0;
                line += 1;
                record_line = line;
                state = State::CellStart;
            }
            (State::AfterQuote, Some(_)) => return Err(TableError::TextAfterQuote { line }),
            (State::CellStart | State::Unquoted, Some(c)) => {
                cell.push(c);
                state = State::Unquoted;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_content_hash_ignores_how_the_table_was_written() {
        let hash = |text| parse(text, Limits::PASTE).unwrap().content_hash();
        let tabs = hash("Datum\tBetrag\n01.03.2026\t12,50\n");
        assert_eq!(hash("Datum;Betrag\r\n\r\n01.03.2026;\"12,50\";\n"), tabs);
        assert_eq!(hash(" Datum \t Betrag\n01.03.2026\t12,50\t\t\n"), tabs);
        assert_ne!(hash("Datum\tBetrag\n01.03.2026\t12,51\n"), tabs);
        assert_ne!(hash("01.03.2026\t12,50\nDatum\tBetrag\n"), tabs);
        assert_ne!(hash("Datum\tBetrag\t01.03.2026\t12,50\n"), tabs);
        assert_ne!(hash("Datum\t\tBetrag\n01.03.2026\t12,50\n"), tabs);
    }

    fn rows(table: &Table) -> Vec<(usize, Vec<&str>)> {
        table
            .rows
            .iter()
            .map(|row| (row.line, row.cells.iter().map(String::as_str).collect()))
            .collect()
    }

    fn paste(text: &str) -> Result<Table, TableError> {
        parse(text, Limits::PASTE)
    }

    const SMALL: Limits = Limits {
        max_bytes: 100,
        max_rows: 3,
        max_columns: 3,
        max_cell_chars: 5,
    };

    #[test]
    fn reads_tab_separated_text_from_a_spreadsheet() {
        // As Excel and LibreOffice Calc put a copied range on the
        // clipboard: CRLF or LF line ends, a final line break, German
        // amounts with commas.
        let text = "Datum\tBetrag\tText\r\n15.03.2026\t1.234,50\tHonorar, März\r\n16.03.2026\t-12,00\tPorto\r\n";
        let table = paste(text).unwrap();
        assert_eq!(table.delimiter, Some(Delimiter::Tab));
        assert_eq!(
            rows(&table),
            [
                (1, vec!["Datum", "Betrag", "Text"]),
                (2, vec!["15.03.2026", "1.234,50", "Honorar, März"]),
                (3, vec!["16.03.2026", "-12,00", "Porto"]),
            ]
        );
    }

    #[test]
    fn reads_a_german_bank_export_with_account_details_above_the_header() {
        let text = "\u{FEFF}Konto;DE00 0000 0000 0000 0000 00\n\
                    Zeitraum;01.01.2026 - 31.12.2026\n\
                    \n\
                    Buchungstag;Valuta;Verwendungszweck;Betrag\n\
                    02.01.2026;02.01.2026;\"Miete; Januar\";-500,00\n\
                    05.01.2026;05.01.2026;Honorar Projekt A, Teil 1;2.000,00\n\
                    07.01.2026;07.01.2026;Bürobedarf;-19,99\n";
        let text = decode(text.as_bytes(), Encoding::Utf8, Limits::FILE).unwrap();
        let table = parse(&text, Limits::FILE).unwrap();
        assert_eq!(table.delimiter, Some(Delimiter::Semicolon));
        assert_eq!(table.rows.len(), 6);
        assert_eq!(
            table.rows[0].cells,
            ["Konto", "DE00 0000 0000 0000 0000 00"]
        );
        assert_eq!(table.rows[2].line, 4, "the blank line keeps its number");
        assert_eq!(
            table.rows[3].cells,
            ["02.01.2026", "02.01.2026", "Miete; Januar", "-500,00"]
        );
    }

    #[test]
    fn reads_an_english_comma_separated_export() {
        let text = "Date,Amount,Description\n2026-03-15,1234.50,\"Fee, March\"\n2026-03-16,-12.00,Postage\n";
        let table = paste(text).unwrap();
        assert_eq!(table.delimiter, Some(Delimiter::Comma));
        assert_eq!(table.rows[1].cells, ["2026-03-15", "1234.50", "Fee, March"]);
    }

    #[test]
    fn german_amounts_do_not_turn_a_semicolon_file_into_a_comma_file() {
        // Every row splits evenly at commas as well; the tie goes to the
        // semicolon.
        let table = paste("01.01.2026;12,50;Porto\n02.01.2026;7,00;Papier\n").unwrap();
        assert_eq!(table.delimiter, Some(Delimiter::Semicolon));
        let table = paste("01.01.2026\t12,50\n02.01.2026\t7,00\n").unwrap();
        assert_eq!(table.delimiter, Some(Delimiter::Tab));
    }

    #[test]
    fn a_comma_in_some_descriptions_does_not_win_over_a_steady_delimiter() {
        let text = "a;b;c\nPorto, Brief;1;x\nPapier;2;y\nMiete;3;z, Januar\n";
        assert_eq!(paste(text).unwrap().delimiter, Some(Delimiter::Semicolon));
    }

    #[test]
    fn text_without_any_delimiter_is_one_cell_per_row() {
        let table = paste("Porto\nPapier\n").unwrap();
        assert_eq!(table.delimiter, None);
        assert_eq!(rows(&table), [(1, vec!["Porto"]), (2, vec!["Papier"])]);
    }

    #[test]
    fn a_chosen_delimiter_overrides_detection() {
        let table = parse_with("12,50\n7,00\n", None, Limits::PASTE).unwrap();
        assert_eq!(rows(&table), [(1, vec!["12,50"]), (2, vec!["7,00"])]);
        let table = parse_with("a;b,c\n", Some(Delimiter::Comma), Limits::PASTE).unwrap();
        assert_eq!(table.rows[0].cells, ["a;b", "c"]);
    }

    #[test]
    fn quoted_cells_hold_delimiters_line_breaks_and_quotes() {
        let text = "\"a\tb\"\t\"zwei\r\nZeilen\"\t\"sagt \"\"Hallo\"\"\"\nnext\t\"\"\tx\n";
        let table = parse_with(text, Some(Delimiter::Tab), Limits::PASTE).unwrap();
        assert_eq!(
            rows(&table),
            [
                (1, vec!["a\tb", "zwei\nZeilen", "sagt \"Hallo\""]),
                (3, vec!["next", "", "x"]),
            ]
        );
    }

    #[test]
    fn a_quote_inside_an_unquoted_cell_is_literal() {
        let table = paste("5\" Rohr;3\n").unwrap();
        assert_eq!(table.rows[0].cells, ["5\" Rohr", "3"]);
    }

    #[test]
    fn every_line_ending_ends_a_line() {
        let table = paste("a;1\rb;2\nc;3\r\nd;4").unwrap();
        assert_eq!(
            rows(&table)
                .iter()
                .map(|(line, cells)| (*line, cells[0]))
                .collect::<Vec<_>>(),
            [(1, "a"), (2, "b"), (3, "c"), (4, "d")]
        );
    }

    #[test]
    fn empty_cells_and_trailing_delimiters_are_kept() {
        let table = paste("a;;c;\n;;x;\n").unwrap();
        assert_eq!(table.rows[0].cells, ["a", "", "c", ""]);
        assert_eq!(table.rows[1].cells, ["", "", "x", ""]);
    }

    #[test]
    fn rows_of_empty_or_blank_cells_are_skipped() {
        let table = paste("a;1\n;;\n \t \n\"\";\n\nb;2\n").unwrap();
        assert_eq!(rows(&table), [(1, vec!["a", "1"]), (6, vec!["b", "2"])]);
    }

    #[test]
    fn nothing_but_blank_lines_is_empty() {
        assert_eq!(paste(""), Err(TableError::Empty));
        assert_eq!(paste("\n\r\n  \n\t\t\t\n"), Err(TableError::Empty));
    }

    #[test]
    fn broken_quoting_is_refused_with_its_line() {
        assert_eq!(
            paste("a;b\nc;\"offen\nd;e\n"),
            Err(TableError::UnclosedQuote { line: 2 })
        );
        assert_eq!(
            paste("a;b\n\"zu\"x;c\n"),
            Err(TableError::TextAfterQuote { line: 2 })
        );
        assert_eq!(
            paste("a;\"zwei\nZeilen\" danach;c\n"),
            Err(TableError::TextAfterQuote { line: 2 })
        );
    }

    #[test]
    fn a_nul_character_is_refused() {
        assert_eq!(paste("a;b\nc\0;d\n"), Err(TableError::Nul { line: 2 }));
        assert_eq!(paste("\"a\0\""), Err(TableError::Nul { line: 1 }));
    }

    #[test]
    fn each_bound_holds_exactly_at_its_limit() {
        let at_limit = "12345;b;c\nx;y;z\n1;2;3\n";
        assert_eq!(parse(at_limit, SMALL).unwrap().rows.len(), 3);
        assert_eq!(
            parse("123456;b\n", SMALL),
            Err(TableError::CellTooLong {
                line: 1,
                column: 1,
                limit: 5
            })
        );
        // Characters count, not bytes.
        assert!(parse("äöüßé;x\n", SMALL).is_ok());
        assert_eq!(
            parse("a;b\nc;\"äöüß\nx\";d\n", SMALL),
            Err(TableError::CellTooLong {
                line: 2,
                column: 2,
                limit: 5
            })
        );
        assert_eq!(
            parse("a;b;c;d\n", SMALL),
            Err(TableError::TooManyColumns { line: 1, limit: 3 })
        );
        assert_eq!(
            parse(&format!("{at_limit}\n\n4;5;6\n"), SMALL),
            Err(TableError::TooManyRows { line: 6, limit: 3 })
        );
        assert_eq!(
            parse(&"x".repeat(101), SMALL),
            Err(TableError::TooLarge { limit: 100 })
        );
        assert!(
            parse(&format!("{}\n", "\n".repeat(99)), SMALL).is_err_and(|e| e == TableError::Empty)
        );
    }

    #[test]
    fn blank_lines_do_not_count_as_rows() {
        let text = format!("a;1\n{}b;2\n", "\n".repeat(90));
        assert_eq!(parse(&text, SMALL).unwrap().rows[1].line, 92);
    }

    #[test]
    fn the_proposed_limits_are_the_documented_ones() {
        assert_eq!(Limits::PASTE.max_bytes, 1_048_576);
        assert_eq!(Limits::FILE.max_bytes, 10_485_760);
        for limits in [Limits::PASTE, Limits::FILE] {
            assert_eq!(limits.max_rows, 5_000);
            assert_eq!(limits.max_columns, 50);
            assert_eq!(limits.max_cell_chars, 1_000);
        }
    }

    /// Hostile input fills the whole paste limit.
    const FULL: usize = Limits::PASTE.max_bytes;

    #[test]
    fn a_quote_that_never_closes_is_refused_at_full_size() {
        let text = format!("\"{}", "a".repeat(FULL - 1));
        assert_eq!(paste(&text), Err(TableError::UnclosedQuote { line: 1 }));
        // Nothing but quotes: escaped quotes inside one huge cell, closed
        // or not.
        assert_eq!(
            paste(&"\"".repeat(FULL - 1)),
            Err(TableError::UnclosedQuote { line: 1 })
        );
        assert_eq!(
            paste(&"\"".repeat(FULL - 2)),
            Err(TableError::CellTooLong {
                line: 1,
                column: 1,
                limit: 1_000
            })
        );
        let text = format!("\"{}\"", "\n".repeat(FULL - 2));
        assert!(matches!(paste(&text), Err(TableError::CellTooLong { .. })));
    }

    #[test]
    fn a_line_full_of_delimiters_is_refused() {
        for delimiter in Delimiter::ALL {
            let text = delimiter.char().to_string().repeat(FULL);
            assert!(paste(&text).is_err());
            assert!(matches!(
                parse_with(&text, Some(delimiter), Limits::PASTE),
                Err(TableError::TooManyColumns { line: 1, .. })
            ));
            let text = format!("a{}", delimiter.char()).repeat(FULL / 2);
            assert!(matches!(
                paste(&text),
                Err(TableError::TooManyColumns { line: 1, .. })
            ));
        }
    }

    #[test]
    fn line_breaks_and_rows_at_full_size_are_refused() {
        assert_eq!(paste(&"\n".repeat(FULL)), Err(TableError::Empty));
        assert_eq!(paste(&"\r".repeat(FULL)), Err(TableError::Empty));
        assert_eq!(
            paste(&"1\n".repeat(FULL / 2)),
            Err(TableError::TooManyRows {
                line: 5_001,
                limit: 5_000
            })
        );
    }

    fn utf8(bytes: &[u8]) -> Result<Cow<'_, str>, TableError> {
        decode(bytes, Encoding::Utf8, Limits::FILE)
    }

    fn windows_1252(bytes: &[u8]) -> Result<Cow<'_, str>, TableError> {
        decode(bytes, Encoding::Windows1252, Limits::FILE)
    }

    #[test]
    fn utf8_files_are_read_with_or_without_byte_order_mark() {
        assert_eq!(utf8(b"a;b\n").unwrap(), "a;b\n");
        assert_eq!(utf8(b"\xEF\xBB\xBFa;\xC3\xBC").unwrap(), "a;ü");
        // "Bürobedarf" in Windows-1252 on the third line.
        assert_eq!(
            utf8(b"a;b\nc;d\nB\xFCrobedarf;1\n"),
            Err(TableError::NotUtf8 { line: 3 })
        );
    }

    #[test]
    fn windows_1252_files_are_read_when_chosen() {
        assert_eq!(
            windows_1252(b"Text;Betrag\nB\xFCrobedarf \x80;\x8412,50\x93\n").unwrap(),
            "Text;Betrag\nBürobedarf €;„12,50“\n"
        );
        assert_eq!(windows_1252(b"plain ASCII").unwrap(), "plain ASCII");
    }

    #[test]
    fn windows_1252_matches_an_independent_table() {
        // Code points for 0x80 to 0x9F as printed by GNU iconv
        // (`iconv -f WINDOWS-1252 -t UTF-32BE`, one byte at a time);
        // 0 marks the bytes iconv refuses.
        const ICONV: [u32; 32] = [
            0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160,
            0x2039, 0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013,
            0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
        ];
        for byte in 0..=u8::MAX {
            let expected = match byte {
                0x80..=0x9F => ICONV[usize::from(byte - 0x80)],
                _ => u32::from(byte),
            };
            assert_eq!(
                windows_1252_char(byte).map(u32::from),
                (expected != 0 || byte == 0).then_some(expected),
                "byte {byte:#04X}"
            );
        }
    }

    #[test]
    fn undefined_windows_1252_bytes_are_refused_with_their_line() {
        for byte in [0x81, 0x8D, 0x8F, 0x90, 0x9D] {
            assert_eq!(
                windows_1252(&[b'a', b'\n', byte]),
                Err(TableError::NotWindows1252 { line: 2 })
            );
        }
    }

    #[test]
    fn utf8_chosen_as_windows_1252_is_refused_instead_of_garbled() {
        assert_eq!(
            windows_1252("Bürobedarf;1\n".as_bytes()),
            Err(TableError::LooksLikeUtf8)
        );
        assert_eq!(
            windows_1252(b"\xEF\xBB\xBFa;b"),
            Err(TableError::LooksLikeUtf8)
        );
    }

    #[test]
    fn utf16_and_oversized_files_are_refused_in_either_encoding() {
        for encoding in [Encoding::Utf8, Encoding::Windows1252] {
            assert_eq!(
                decode(b"\xFF\xFEa\0", encoding, Limits::FILE),
                Err(TableError::Utf16)
            );
            assert_eq!(
                decode(b"\xFE\xFF\0a", encoding, Limits::FILE),
                Err(TableError::Utf16)
            );
            assert_eq!(
                decode(&[b'a'; 101], encoding, SMALL),
                Err(TableError::TooLarge { limit: 100 })
            );
        }
    }

    #[test]
    fn spreadsheet_documents_are_refused_in_either_encoding() {
        let documents: [&[u8]; 2] = [
            b"PK\x03\x04\x14\0\0\0mimetypeapplication/vnd.oasis",
            b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1\0\0",
        ];
        for document in documents {
            for encoding in [Encoding::Utf8, Encoding::Windows1252] {
                assert_eq!(
                    decode(document, encoding, Limits::FILE),
                    Err(TableError::Spreadsheet)
                );
            }
        }
        // Text that merely starts with the same letters is text.
        assert_eq!(utf8(b"PK;Betrag\n").unwrap(), "PK;Betrag\n");
    }

    #[test]
    fn files_are_decoded_then_split() {
        let table = parse_file(
            b"Text;Betrag\nB\xFCro;12,50\n",
            Encoding::Windows1252,
            Limits::FILE,
        )
        .unwrap();
        assert_eq!(table.delimiter, Some(Delimiter::Semicolon));
        assert_eq!(table.rows[1].cells, ["Büro", "12,50"]);
        let single = parse_file_with(b"a;b\n", Encoding::Utf8, None, Limits::FILE).unwrap();
        assert_eq!(single.rows[0].cells, ["a;b"]);
        assert_eq!(
            parse_file(b"a;\xFC\n", Encoding::Utf8, Limits::FILE),
            Err(TableError::NotUtf8 { line: 1 })
        );
    }

    #[test]
    fn the_file_limit_counts_bytes_of_the_file_not_of_the_decoded_text() {
        // Fifty "€" are 50 bytes in Windows-1252 but 150 in UTF-8.
        let file = [b"a;".as_slice(), &[0x80; 50]].concat();
        let limits = Limits {
            max_bytes: 100,
            ..Limits::FILE
        };
        let table = parse_file(&file, Encoding::Windows1252, limits).unwrap();
        assert_eq!(table.rows[0].cells[1], "€".repeat(50));
        assert_eq!(
            parse_file(&[b'a'; 101], Encoding::Utf8, limits),
            Err(TableError::TooLarge { limit: 100 })
        );
    }

    #[test]
    fn a_nul_byte_survives_decoding_and_is_refused_by_the_parser() {
        let text = windows_1252(b"a;\0\n").unwrap();
        assert_eq!(parse(&text, Limits::FILE), Err(TableError::Nul { line: 1 }));
    }

    #[test]
    fn errors_read_as_english_sentences_for_logs() {
        assert_eq!(
            TableError::CellTooLong {
                line: 4,
                column: 2,
                limit: 1_000
            }
            .to_string(),
            "line 4, column 2: more than 1000 characters"
        );
    }
}

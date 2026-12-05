//! Reading LibreOffice Calc files (ODS) into a table.
//!
//! An ODS file is a ZIP archive whose `content.xml` holds every sheet.
//! One sheet becomes the same [`Table`] that pasted text and CSV files
//! become, so mapping, preview and duplicate check stay the same. Each
//! cell's text is what the cell shows, as Calc's CSV export writes it
//! with "save cell content as shown". Behind number, currency and date
//! cells the stored value is kept as well (see [`Value`]): the shown text
//! may be rounded or in any format, while the stored value is exact.
//!
//! Choices made where a sheet holds more than plain cells:
//!
//! - A formula cell gives the result the file stored; nothing is
//!   recalculated. The cell is marked, so the preview can say so.
//! - Merged cells: the first cell holds the value; the cells it covers
//!   count as empty, even when the file kept text in them, because the
//!   sheet doesn't show it.
//! - Hidden and filtered rows are read like the others, as the CSV export
//!   does, and counted, so the preview can say how many there are
//!   (maintainer decision 2026-12-05). Hidden columns are just columns.
//! - Comments, drawings and text boxes in cells are not cell text.
//! - Rows and cells repeated by the file count once per repetition, but
//!   only rows and cells with text are expanded, so the million empty
//!   rows a sheet ends with cost nothing. Rows keep their numbers in the
//!   sheet as their lines.
//!
//! The file comes from an upload. The archive is read within the bounds
//! of [`super::zip`], `content.xml` at most [`CONTENT_CAP`] unpacked, the
//! XML without any DTD (a `DOCTYPE` is refused) and only with the
//! predefined and numeric entities, with a bounded element depth, and
//! the table within the [`Limits`] that CSV files have.

use quick_xml::Reader;
use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};

use super::table::{CellValue, Limits, Row, Table, TableError, Value};
use super::zip::{Archive, ZipError, ZipLimits};
use crate::german;

/// The most `content.xml` may unpack to. Calc writes a few hundred bytes
/// per filled cell, so this leaves room for several sheets at the row and
/// column limits.
pub const CONTENT_CAP: usize = 64 * 1024 * 1024;

const ZIP_LIMITS: ZipLimits = ZipLimits { max_entries: 1_000 };
const MANIFEST_CAP: usize = 1024 * 1024;
const MAX_SHEETS: usize = 1_000;
const MAX_DEPTH: usize = 100;
const MAX_SHEET_NAME_CHARS: usize = 100;
const MIMETYPE: &str = "application/vnd.oasis.opendocument.spreadsheet";
const TEMPLATE_MIMETYPE: &str = "application/vnd.oasis.opendocument.spreadsheet-template";

/// Why a file can't be read as an ODS file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OdsError {
    /// More bytes than [`Limits::max_bytes`].
    TooLarge { limit: usize },
    /// A broken archive or XML, or one using what no spreadsheet program
    /// writes.
    Damaged,
    /// Saved with a password.
    Encrypted,
    /// An Excel workbook (XLSX), which is a ZIP archive too.
    Xlsx,
    /// Another OpenDocument file, such as a text document, or a ZIP
    /// archive that is no office document at all.
    OtherDocument,
    /// More than this reader takes: too many entries or sheets, or more
    /// than [`CONTENT_CAP`] of unpacked content.
    Oversized,
}

/// The sheets of an ODS file and the table read from one of them.
#[derive(Debug, PartialEq, Eq)]
pub struct Workbook {
    /// The names of all sheets, in order.
    pub sheets: Vec<String>,
    /// The index in [`Workbook::sheets`] of the sheet read.
    pub sheet: usize,
    /// The table of that sheet, or why it couldn't be read. An empty sheet
    /// is [`TableError::Empty`].
    pub table: Result<Table, TableError>,
    /// The lines of rows of that sheet with text that are hidden or
    /// filtered out.
    pub hidden_lines: Vec<usize>,
}

/// Whether a file is a ZIP archive, as ODS files are, by its first bytes.
pub fn is_archive(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04")
}

/// Reads one sheet of an ODS file: the one at index `sheet`, or, if that
/// is `None` or there is no such sheet, the first one with any text.
pub fn read(bytes: &[u8], sheet: Option<usize>, limits: Limits) -> Result<Workbook, OdsError> {
    if bytes.len() > limits.max_bytes {
        return Err(OdsError::TooLarge {
            limit: limits.max_bytes,
        });
    }
    let archive = Archive::open(bytes, ZIP_LIMITS).map_err(from_zip)?;
    match archive.read("mimetype", 256).map_err(from_zip)? {
        Some(mimetype) => {
            let mimetype = mimetype.trim_ascii();
            if mimetype != MIMETYPE.as_bytes() && mimetype != TEMPLATE_MIMETYPE.as_bytes() {
                return Err(OdsError::OtherDocument);
            }
        }
        None if archive.contains("[Content_Types].xml") => return Err(OdsError::Xlsx),
        None => return Err(OdsError::OtherDocument),
    }
    // A password protects the entries inside, not the archive, and the
    // manifest says how; the encrypted content would only read as damaged.
    if let Some(manifest) = archive
        .read("META-INF/manifest.xml", MANIFEST_CAP)
        .map_err(from_zip)?
        && manifest
            .windows(b"encryption-data".len())
            .any(|window| window == b"encryption-data")
    {
        return Err(OdsError::Encrypted);
    }
    let content = archive
        .read("content.xml", CONTENT_CAP)
        .map_err(from_zip)?
        .ok_or(OdsError::Damaged)?;
    let content = std::str::from_utf8(&content).map_err(|_| OdsError::Damaged)?;
    let workbook = Parser::new(sheet, limits).parse(content)?;
    match workbook {
        Some(workbook) => Ok(workbook),
        // No sheet at that index.
        None => Parser::new(None, limits)
            .parse(content)?
            .ok_or(OdsError::Damaged),
    }
}

fn from_zip(error: ZipError) -> OdsError {
    match error {
        ZipError::Damaged | ZipError::Unsupported => OdsError::Damaged,
        ZipError::Encrypted => OdsError::Encrypted,
        ZipError::TooManyEntries { .. } | ZipError::TooLarge { .. } => OdsError::Oversized,
    }
}

/// What an open element is, as far as reading cells is concerned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Element {
    Spreadsheet,
    Sheet,
    Row,
    Cell,
    Paragraph,
    /// Content that isn't cell text, such as a comment, with everything
    /// inside it.
    Skipped,
    Other,
}

struct Parser {
    limits: Limits,
    /// The sheet asked for, or `None` for the first one with text.
    chosen: Option<usize>,
    sheets: Vec<String>,
    picked: Option<Workbook>,
    sheet: Option<SheetState>,
    row: Option<RowState>,
    cell: Option<CellState>,
    /// The number of open skipped elements.
    skipped: usize,
}

struct SheetState {
    index: usize,
    /// Whether its rows are read; when not, it only counts as a sheet.
    building: bool,
    rows: Vec<Row>,
    /// The number of the next row in the sheet.
    line: usize,
    hidden_lines: Vec<usize>,
    error: Option<TableError>,
}

struct RowState {
    repeat: usize,
    hidden: bool,
    cells: Vec<String>,
    values: Vec<CellValue>,
    /// The column of the next cell.
    column: usize,
}

struct CellState {
    repeat: usize,
    /// Covered by a merged cell: empty whatever it holds.
    covered: bool,
    value: Option<Value>,
    formula: bool,
    /// The text for a cell without any paragraph, from its value.
    fallback: Option<String>,
    text: String,
    chars: usize,
    paragraphs: usize,
    in_paragraph: bool,
    /// The last character was white space written as such, which makes
    /// any directly following white space vanish (ODF 1.3, part 3,
    /// section 6.1.2).
    after_space: bool,
}

impl Parser {
    fn new(chosen: Option<usize>, limits: Limits) -> Self {
        Self {
            limits,
            chosen,
            sheets: Vec::new(),
            picked: None,
            sheet: None,
            row: None,
            cell: None,
            skipped: 0,
        }
    }

    /// The workbook, or `None` if the chosen sheet doesn't exist.
    fn parse(mut self, content: &str) -> Result<Option<Workbook>, OdsError> {
        let mut reader = Reader::from_str(content);
        let mut stack: Vec<Element> = Vec::new();
        loop {
            match reader.read_event().map_err(|_| OdsError::Damaged)? {
                Event::DocType(_) => return Err(OdsError::Damaged),
                Event::Start(start) => {
                    let element = self.open(&start, stack.last().copied())?;
                    stack.push(element);
                    if stack.len() > MAX_DEPTH {
                        return Err(OdsError::Damaged);
                    }
                }
                Event::Empty(start) => {
                    let element = self.open(&start, stack.last().copied())?;
                    self.close(element);
                }
                Event::End(_) => {
                    let element = stack.pop().ok_or(OdsError::Damaged)?;
                    self.close(element);
                }
                Event::Text(text) => self.text(&text.xml10_content()),
                Event::CData(data) => self.text(&data.xml10_content()),
                Event::GeneralRef(reference) => {
                    let character = match reference.resolve_char_ref() {
                        Ok(Some(character)) => character,
                        Ok(None) => match &*reference {
                            "lt" => '<',
                            "gt" => '>',
                            "amp" => '&',
                            "apos" => '\'',
                            "quot" => '"',
                            _ => return Err(OdsError::Damaged),
                        },
                        Err(_) => return Err(OdsError::Damaged),
                    };
                    self.text(character.encode_utf8(&mut [0; 4]));
                }
                Event::Eof => break,
                Event::Comment(_) | Event::Decl(_) | Event::PI(_) => {}
            }
        }
        if !stack.is_empty() || self.sheets.is_empty() {
            return Err(OdsError::Damaged);
        }
        if let Some(mut picked) = self.picked {
            picked.sheets = self.sheets;
            return Ok(Some(picked));
        }
        if self.chosen.is_some() {
            return Ok(None);
        }
        Ok(Some(Workbook {
            sheets: self.sheets,
            sheet: 0,
            table: Err(TableError::Empty),
            hidden_lines: Vec::new(),
        }))
    }

    fn open(
        &mut self,
        start: &BytesStart<'_>,
        parent: Option<Element>,
    ) -> Result<Element, OdsError> {
        if self.skipped > 0 {
            self.skipped += 1;
            return Ok(Element::Skipped);
        }
        let name = start.name().0;
        let building = self.sheet.as_ref().is_some_and(|sheet| sheet.building);
        Ok(match name {
            "office:spreadsheet" => Element::Spreadsheet,
            "table:table" if parent == Some(Element::Spreadsheet) => {
                self.start_sheet(start)?;
                Element::Sheet
            }
            "table:table-row" if building && self.row.is_none() => {
                let hidden = matches!(
                    attribute(start, "table:visibility")?.as_deref(),
                    Some("collapse" | "filter")
                );
                self.row = Some(RowState {
                    repeat: repeat(start, "table:number-rows-repeated")?,
                    hidden,
                    cells: Vec::new(),
                    values: Vec::new(),
                    column: 0,
                });
                Element::Row
            }
            "table:table-cell" | "table:covered-table-cell"
                if parent == Some(Element::Row) && self.row.is_some() =>
            {
                self.cell = Some(cell_state(start, name == "table:covered-table-cell")?);
                Element::Cell
            }
            "text:p" | "text:h" if self.cell.as_ref().is_some_and(|cell| !cell.in_paragraph) => {
                // Paragraphs of a cell are its lines.
                if self.cell.as_ref().is_some_and(|cell| cell.paragraphs > 0) {
                    self.push('\n');
                }
                if let Some(cell) = &mut self.cell {
                    cell.paragraphs += 1;
                    cell.in_paragraph = true;
                    cell.after_space = true;
                }
                Element::Paragraph
            }
            "text:s" => {
                let count = attribute(start, "text:c")?
                    .and_then(|count| count.parse::<usize>().ok())
                    .unwrap_or(1);
                for _ in 0..count.min(self.limits.max_cell_chars + 1) {
                    self.push_written(' ');
                }
                Element::Other
            }
            "text:tab" => {
                self.push_written('\t');
                Element::Other
            }
            "text:line-break" => {
                self.push_written('\n');
                Element::Other
            }
            "office:annotation" | "office:annotation-end" | "text:note" => {
                self.skipped = 1;
                Element::Skipped
            }
            _ if name.starts_with("draw:") || name.starts_with("dr3d:") => {
                self.skipped = 1;
                Element::Skipped
            }
            _ => Element::Other,
        })
    }

    fn close(&mut self, element: Element) {
        match element {
            Element::Skipped => self.skipped -= 1,
            Element::Paragraph => {
                if let Some(cell) = &mut self.cell {
                    cell.in_paragraph = false;
                }
            }
            Element::Cell => {
                if let Some(cell) = self.cell.take() {
                    self.finish_cell(cell);
                }
            }
            Element::Row => {
                if let Some(row) = self.row.take() {
                    self.finish_row(row);
                }
            }
            Element::Sheet => self.finish_sheet(),
            Element::Spreadsheet | Element::Other => {}
        }
    }

    fn start_sheet(&mut self, start: &BytesStart<'_>) -> Result<(), OdsError> {
        let index = self.sheets.len();
        if index >= MAX_SHEETS {
            return Err(OdsError::Oversized);
        }
        let name = attribute(start, "table:name")?.unwrap_or_default();
        let name: String = name
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_SHEET_NAME_CHARS)
            .collect();
        let name = name.trim();
        self.sheets.push(if name.is_empty() {
            format!("Tabelle {}", index + 1)
        } else {
            name.to_owned()
        });
        let building = match self.chosen {
            Some(chosen) => chosen == index,
            None => self.picked.is_none(),
        };
        self.sheet = Some(SheetState {
            index,
            building,
            rows: Vec::new(),
            line: 1,
            hidden_lines: Vec::new(),
            error: None,
        });
        Ok(())
    }

    fn finish_sheet(&mut self) {
        let Some(sheet) = self.sheet.take() else {
            return;
        };
        // A sheet that failed stopped building, but was read.
        if !sheet.building && sheet.error.is_none() {
            return;
        }
        let table = match sheet.error {
            Some(error) => Err(error),
            None if sheet.rows.is_empty() => Err(TableError::Empty),
            None => Ok(Table {
                delimiter: None,
                rows: sheet.rows,
            }),
        };
        if self.chosen.is_none() && table == Err(TableError::Empty) {
            return;
        }
        self.picked = Some(Workbook {
            sheets: Vec::new(),
            sheet: sheet.index,
            table,
            hidden_lines: sheet.hidden_lines,
        });
    }

    /// Stops reading the sheet's rows, which can't make a table.
    fn fail(&mut self, error: TableError) {
        if let Some(sheet) = &mut self.sheet {
            sheet.error = Some(error);
            sheet.building = false;
        }
        self.row = None;
        self.cell = None;
    }

    fn line(&self) -> usize {
        self.sheet.as_ref().map_or(0, |sheet| sheet.line)
    }

    /// The cell that text currently goes into, if any.
    fn text_cell(&mut self) -> Option<&mut CellState> {
        if self.skipped > 0 {
            return None;
        }
        self.cell
            .as_mut()
            .filter(|cell| cell.in_paragraph && !cell.covered)
    }

    /// Adds text from the file, in which runs of white space count once.
    fn text(&mut self, text: &str) {
        for character in text.chars() {
            let Some(cell) = self.text_cell() else {
                return;
            };
            let space = matches!(character, ' ' | '\t' | '\r' | '\n');
            if space && cell.after_space {
                continue;
            }
            cell.after_space = space;
            if !self.push(if space { ' ' } else { character }) {
                return;
            }
        }
    }

    /// Adds a character written as an element, such as `<text:s/>`, which
    /// white space never swallows.
    fn push_written(&mut self, character: char) {
        if let Some(cell) = self.text_cell() {
            cell.after_space = false;
            self.push(character);
        }
    }

    /// Adds a character to the cell, or fails the sheet if the cell gets
    /// too long. Whether the cell is still being read.
    fn push(&mut self, character: char) -> bool {
        let limit = self.limits.max_cell_chars;
        let line = self.line();
        let column = self.row.as_ref().map_or(0, |row| row.column) + 1;
        let Some(cell) = &mut self.cell else {
            return false;
        };
        if cell.covered {
            return true;
        }
        cell.chars += 1;
        if cell.chars > limit {
            // A cell that is too long fails its sheet, not the file.
            self.fail(TableError::CellTooLong {
                line,
                column,
                limit,
            });
            return false;
        }
        cell.text.push(character);
        true
    }

    fn finish_cell(&mut self, cell: CellState) {
        let line = self.line();
        let limit = self.limits.max_columns;
        let Some(row) = &mut self.row else {
            return;
        };
        let text = if cell.paragraphs == 0 {
            cell.fallback.unwrap_or_default()
        } else {
            cell.text
        };
        let start = row.column;
        row.column = row.column.saturating_add(cell.repeat);
        if cell.covered || text.trim().is_empty() {
            return;
        }
        if row.column > limit {
            self.fail(TableError::TooManyColumns { line, limit });
            return;
        }
        let Some(row) = &mut self.row else {
            return;
        };
        row.cells.resize(start, String::new());
        for column in start..row.column {
            row.cells.push(text.clone());
            if cell.value.is_some() || cell.formula {
                row.values.push(CellValue {
                    column,
                    value: cell.value.clone(),
                    formula: cell.formula,
                });
            }
        }
    }

    fn finish_row(&mut self, row: RowState) {
        let limit = self.limits.max_rows;
        let Some(sheet) = &mut self.sheet else {
            return;
        };
        let first = sheet.line;
        sheet.line = sheet.line.saturating_add(row.repeat);
        if row.cells.is_empty() {
            return;
        }
        for line in first..first.saturating_add(row.repeat) {
            let Some(sheet) = &mut self.sheet else {
                return;
            };
            if sheet.rows.len() >= limit {
                self.fail(TableError::TooManyRows { line, limit });
                return;
            }
            sheet.rows.push(Row {
                line,
                cells: row.cells.clone(),
                values: row.values.clone(),
            });
            if row.hidden {
                sheet.hidden_lines.push(line);
            }
        }
    }
}

fn cell_state(start: &BytesStart<'_>, covered: bool) -> Result<CellState, OdsError> {
    let value = match attribute(start, "office:value-type")?.as_deref() {
        Some(kind @ ("float" | "currency")) => {
            let currency = if kind == "currency" {
                attribute(start, "office:currency")?
            } else {
                None
            };
            attribute(start, "office:value")?
                .and_then(|value| decimal(&value))
                .map(|decimal| Value::Number { decimal, currency })
        }
        Some("date") => attribute(start, "office:date-value")?
            .and_then(|value| date(&value))
            .map(Value::Date),
        _ => None,
    };
    let fallback = match &value {
        Some(Value::Number { decimal, .. }) => Some(decimal.replace('.', ",")),
        Some(Value::Date(date)) => Some(german::format_date(*date)),
        None => attribute(start, "office:string-value")?,
    };
    Ok(CellState {
        repeat: repeat(start, "table:number-columns-repeated")?,
        covered,
        value,
        formula: attribute(start, "table:formula")?.is_some(),
        fallback,
        text: String::new(),
        chars: 0,
        paragraphs: 0,
        in_paragraph: false,
        after_space: true,
    })
}

/// The value of an attribute, with entities resolved.
fn attribute(start: &BytesStart<'_>, name: &str) -> Result<Option<String>, OdsError> {
    for attribute in start.attributes() {
        let attribute = attribute.map_err(|_| OdsError::Damaged)?;
        if attribute.key.0 == name {
            let value = attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(|_| OdsError::Damaged)?;
            return Ok(Some(value.into_owned()));
        }
    }
    Ok(None)
}

/// A repetition count, at least 1.
fn repeat(start: &BytesStart<'_>, name: &str) -> Result<usize, OdsError> {
    match attribute(start, name)? {
        None => Ok(1),
        Some(count) => match count.trim().parse::<usize>() {
            Ok(count) if count >= 1 => Ok(count),
            _ => Err(OdsError::Damaged),
        },
    }
}

/// A stored number (an `xsd:double` such as `-1.5E+3`) as exact decimal
/// text such as `-1500`, or `None` for one that is no finite number of a
/// size an amount could have.
fn decimal(text: &str) -> Option<String> {
    let text = text.trim();
    let (negative, rest) = match text.as_bytes().first()? {
        b'-' => (true, &text[1..]),
        b'+' => (false, &text[1..]),
        _ => (false, text),
    };
    let (mantissa, exponent) = match rest.find(['e', 'E']) {
        Some(at) => (&rest[..at], rest[at + 1..].parse::<i32>().ok()?),
        None => (rest, 0),
    };
    if !(-40..=40).contains(&exponent) {
        return None;
    }
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits_only = |part: &str| part.bytes().all(|b| b.is_ascii_digit());
    if (whole.is_empty() && fraction.is_empty()) || !digits_only(whole) || !digits_only(fraction) {
        return None;
    }
    let digits = format!("{whole}{fraction}");
    let point = i32::try_from(whole.len()).ok()?.checked_add(exponent)?;
    let (whole, fraction) = if point <= 0 {
        let zeros = "0".repeat(usize::try_from(-point).ok()?);
        ("0".to_owned(), format!("{zeros}{digits}"))
    } else {
        let point = usize::try_from(point).ok()?;
        if point >= digits.len() {
            (
                format!("{digits}{}", "0".repeat(point - digits.len())),
                String::new(),
            )
        } else {
            (digits[..point].to_owned(), digits[point..].to_owned())
        }
    };
    let whole = whole.trim_start_matches('0');
    let whole = if whole.is_empty() { "0" } else { whole };
    let fraction = fraction.trim_end_matches('0');
    let sign = if negative && (whole != "0" || !fraction.is_empty()) {
        "-"
    } else {
        ""
    };
    Some(if fraction.is_empty() {
        format!("{sign}{whole}")
    } else {
        format!("{sign}{whole}.{fraction}")
    })
}

/// A stored date (an `xsd:date` or `xsd:dateTime` such as
/// `2026-03-01T12:00:00`), without its time.
fn date(text: &str) -> Option<jiff::civil::Date> {
    let text = text.trim();
    let day = text.get(..10)?;
    if text.len() > 10 && !text[10..].starts_with('T') {
        return None;
    }
    german::parse_date(day).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::mapping::{self, Note};
    use crate::import::table::{self, Encoding};
    use crate::import::zip::tests::{File, build};

    const ODS: &[u8] = include_bytes!("../../fixtures/import/zahlungen.ods");
    const CSV: &[u8] = include_bytes!("../../fixtures/import/zahlungen.csv");

    /// An ODS file around the body of a `content.xml`.
    fn ods(body: &str) -> Vec<u8> {
        let content = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
             <office:document-content \
             xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
             xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
             xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
             xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\">\
             <office:body><office:spreadsheet>{body}</office:spreadsheet></office:body>\
             </office:document-content>"
        );
        build(&[
            File {
                name: "mimetype",
                data: MIMETYPE.as_bytes(),
                deflate: false,
            },
            File {
                name: "content.xml",
                data: content.as_bytes(),
                deflate: true,
            },
        ])
    }

    fn sheet(name: &str, rows: &str) -> String {
        format!("<table:table table:name=\"{name}\">{rows}</table:table>")
    }

    fn text_cell(text: &str) -> String {
        format!(
            "<table:table-cell office:value-type=\"string\"><text:p>{text}</text:p></table:table-cell>"
        )
    }

    fn row(cells: &[&str]) -> String {
        let cells: String = cells.iter().map(|text| text_cell(text)).collect();
        format!("<table:table-row>{cells}</table:table-row>")
    }

    fn read_body(body: &str) -> Result<Workbook, OdsError> {
        read(&ods(body), None, Limits::FILE)
    }

    fn table_of(body: &str) -> Table {
        read_body(body).unwrap().table.unwrap()
    }

    /// The rows as (line, cells).
    fn lines(table: &Table) -> Vec<(usize, Vec<&str>)> {
        table
            .rows
            .iter()
            .map(|row| (row.line, row.cells.iter().map(String::as_str).collect()))
            .collect()
    }

    #[test]
    fn a_calc_file_reads_like_its_csv_export() {
        let workbook = read(ODS, None, Limits::FILE).unwrap();
        assert_eq!(workbook.sheets, ["Zahlungen 2026", "Notizen"]);
        assert_eq!(workbook.sheet, 0);
        assert_eq!(workbook.hidden_lines, [4]);
        let from_ods = workbook.table.unwrap();
        let from_csv = table::parse_file(CSV, Encoding::Utf8, Limits::FILE).unwrap();
        // The cells match; only the lines differ after the cell with two
        // paragraphs, which takes two lines in the CSV file.
        let cells = |table: &Table| -> Vec<Vec<String>> {
            table
                .rows
                .iter()
                .map(|row| {
                    let used = row
                        .cells
                        .iter()
                        .rposition(|cell| !cell.is_empty())
                        .map_or(0, |last| last + 1);
                    row.cells[..used].to_vec()
                })
                .collect()
        };
        assert_eq!(cells(&from_ods), cells(&from_csv));
        assert_eq!(from_ods.content_hash(), from_csv.content_hash());
        assert_eq!(
            from_ods.rows.iter().map(|row| row.line).collect::<Vec<_>>(),
            [1, 2, 3, 4, 6, 7]
        );

        let suggestion = mapping::suggest(&from_ods);
        assert_eq!(suggestion, mapping::suggest(&from_csv));
        let mapping = suggestion.mapping().expect("a complete suggestion");
        let entries = |table: &Table| -> Vec<_> {
            mapping::read(table, &mapping)
                .unwrap()
                .into_iter()
                .map(|reading| reading.result)
                .collect()
        };
        assert_eq!(entries(&from_ods), entries(&from_csv));
        let notes: Vec<Vec<Note>> = mapping::read(&from_ods, &mapping)
            .unwrap()
            .into_iter()
            .map(|reading| reading.notes)
            .collect();
        assert_eq!(
            notes,
            [
                vec![Note::AmountFormula],
                vec![Note::AmountFormula, Note::Rounded("-23.7524".to_owned())],
                vec![],
                vec![],
                vec![],
            ]
        );
    }

    #[test]
    fn another_sheet_can_be_chosen() {
        let workbook = read(ODS, Some(1), Limits::FILE).unwrap();
        assert_eq!(workbook.sheet, 1);
        assert_eq!(
            lines(&workbook.table.unwrap()),
            [(1, vec!["Nur zur Erinnerung"])]
        );
        // A sheet that doesn't exist counts as not chosen.
        assert_eq!(read(ODS, Some(2), Limits::FILE).unwrap().sheet, 0);
    }

    #[test]
    fn the_first_sheet_with_text_is_read_by_default() {
        let body = [
            sheet(
                "Leer",
                "<table:table-row><table:table-cell/></table:table-row>",
            ),
            sheet("Daten", &row(&["a"])),
            sheet("Mehr", &row(&["b"])),
        ]
        .concat();
        let workbook = read_body(&body).unwrap();
        assert_eq!(workbook.sheets, ["Leer", "Daten", "Mehr"]);
        assert_eq!(workbook.sheet, 1);
        let empty = read(&ods(&body), Some(0), Limits::FILE).unwrap();
        assert_eq!((empty.sheet, empty.table), (0, Err(TableError::Empty)));
        let none = read_body(&sheet("", "")).unwrap();
        assert_eq!(none.sheets, ["Tabelle 1"]);
        assert_eq!(none.table, Err(TableError::Empty));
    }

    #[test]
    fn repeated_rows_and_cells_expand_only_where_they_hold_text() {
        let body = sheet(
            "S",
            &[
                "<table:table-row table:number-rows-repeated=\"2\">",
                &text_cell("x"),
                "<table:table-cell table:number-columns-repeated=\"16000\"/>",
                "<table:table-cell table:number-columns-repeated=\"2\" office:value-type=\"string\"><text:p>y</text:p></table:table-cell>",
                "</table:table-row>",
                "<table:table-row table:number-rows-repeated=\"1048570\"><table:table-cell table:number-columns-repeated=\"16384\"/></table:table-row>",
                &row(&["z"]),
            ]
            .concat(),
        );
        let limits = Limits {
            max_columns: 20_000,
            ..Limits::FILE
        };
        let table = read(&ods(&body), None, limits).unwrap().table.unwrap();
        assert_eq!(table.rows.len(), 3);
        assert_eq!(table.rows[0].line, 1);
        assert_eq!(table.rows[1].line, 2);
        assert_eq!(table.rows[0].cells.len(), 16_003);
        assert_eq!(table.rows[0].cells[16_002], "y");
        assert_eq!(table.rows[2].line, 1_048_573);
        assert_eq!(table.rows[2].cells, ["z"]);
    }

    #[test]
    fn the_table_limits_hold_however_the_file_repeats() {
        let many_rows = sheet(
            "S",
            &format!(
                "<table:table-row table:number-rows-repeated=\"1000000\">{}</table:table-row>",
                text_cell("x")
            ),
        );
        assert_eq!(
            read_body(&many_rows).unwrap().table,
            Err(TableError::TooManyRows {
                line: 5_001,
                limit: 5_000
            })
        );
        let wide = sheet(
            "S",
            "<table:table-row><table:table-cell table:number-columns-repeated=\"50\"/>\
             <table:table-cell office:value-type=\"string\"><text:p>x</text:p></table:table-cell></table:table-row>",
        );
        assert_eq!(
            read_body(&wide).unwrap().table,
            Err(TableError::TooManyColumns { line: 1, limit: 50 })
        );
        let long = sheet("S", &row(&["", &"ä".repeat(1_001)]));
        assert_eq!(
            read_body(&long).unwrap().table,
            Err(TableError::CellTooLong {
                line: 1,
                column: 2,
                limit: 1_000
            })
        );
        let spaces = sheet("S", &row(&["<text:s text:c=\"1000000000\"/>"]));
        assert!(matches!(
            read_body(&spaces).unwrap().table,
            Err(TableError::CellTooLong { .. })
        ));
        // A failed sheet doesn't hide the others.
        let workbook = read_body(&[long, sheet("T", &row(&["ok"]))].concat()).unwrap();
        assert_eq!(workbook.sheets, ["S", "T"]);
        assert_eq!(workbook.sheet, 0);
    }

    #[test]
    fn cell_text_is_what_the_cell_shows() {
        let body = sheet(
            "S",
            &[
                "<table:table-row>",
                &text_cell("  zwei <text:s text:c=\"2\"/>Leer\n zeichen<text:tab/>Tab"),
                &text_cell("<text:span>A</text:span>&amp;&#x42;&lt;<text:line-break/>neu"),
                "<table:table-cell><text:p>eins</text:p><text:p>zwei</text:p></table:table-cell>",
                "<table:table-cell><office:annotation><text:p>Notiz</text:p></office:annotation><text:p>sichtbar</text:p></table:table-cell>",
                "<table:table-cell><draw:frame><draw:text-box><text:p>Bild</text:p></draw:text-box></draw:frame></table:table-cell>",
                "<table:table-cell table:number-columns-spanned=\"2\"><text:p>verbunden</text:p></table:table-cell>",
                "<table:covered-table-cell><text:p>verdeckt</text:p></table:covered-table-cell>",
                &text_cell("ende"),
                "</table:table-row>",
            ]
            .concat(),
        );
        assert_eq!(
            lines(&table_of(&body)),
            [(
                1,
                vec![
                    "zwei   Leer zeichen\tTab",
                    "A&B<\nneu",
                    "eins\nzwei",
                    "sichtbar",
                    "",
                    "verbunden",
                    "",
                    "ende"
                ]
            )]
        );
    }

    #[test]
    fn stored_values_and_formulas_are_kept_behind_the_text() {
        let body = sheet(
            "S",
            "<table:table-row>\
             <table:table-cell office:value-type=\"date\" office:date-value=\"2026-03-01T14:30:00\"><text:p>01.03.26</text:p></table:table-cell>\
             <table:table-cell office:value-type=\"float\" office:value=\"1.5E+3\" table:formula=\"of:=[.B2]*3\"><text:p>1.500</text:p></table:table-cell>\
             <table:table-cell office:value-type=\"currency\" office:currency=\"USD\" office:value=\"-0.5\"><text:p>-0,50 $</text:p></table:table-cell>\
             <table:table-cell office:value-type=\"percentage\" office:value=\"0.19\"><text:p>19 %</text:p></table:table-cell>\
             <table:table-cell office:value-type=\"float\" office:value=\"12.5\"/>\
             <table:table-cell office:value-type=\"string\" office:string-value=\"ohne Absatz\"/>\
             <table:table-cell office:value-type=\"float\" office:value=\"7\"><text:p></text:p></table:table-cell>\
             </table:table-row>",
        );
        let table = table_of(&body);
        let row = &table.rows[0];
        assert_eq!(
            row.cells,
            [
                "01.03.26",
                "1.500",
                "-0,50 $",
                "19 %",
                "12,5",
                "ohne Absatz"
            ]
        );
        assert_eq!(
            row.value(0),
            Some(&Value::Date(jiff::civil::date(2026, 3, 1)))
        );
        assert_eq!(
            row.value(1),
            Some(&Value::Number {
                decimal: "1500".to_owned(),
                currency: None
            })
        );
        assert!(row.is_formula(1));
        assert!(!row.is_formula(0));
        assert_eq!(
            row.value(2),
            Some(&Value::Number {
                decimal: "-0.5".to_owned(),
                currency: Some("USD".to_owned())
            })
        );
        assert_eq!(row.value(3), None);
        assert_eq!(
            row.value(4),
            Some(&Value::Number {
                decimal: "12.5".to_owned(),
                currency: None
            })
        );
        assert_eq!(row.value(6), None, "shows nothing, so isn't read");
    }

    #[test]
    fn stored_numbers_become_exact_decimal_text() {
        let cases = [
            ("1234.5", Some("1234.5")),
            ("-19.96", Some("-19.96")),
            ("+7", Some("7")),
            ("1.5E+3", Some("1500")),
            ("1.25e-2", Some("0.0125")),
            ("0.30000000000000004", Some("0.30000000000000004")),
            ("007.500", Some("7.5")),
            ("-0", Some("0")),
            (".5", Some("0.5")),
            ("5.", Some("5")),
            ("1E41", None),
            ("INF", None),
            ("NaN", None),
            ("1,5", None),
            ("", None),
            ("-", None),
            (".", None),
        ];
        for (stored, expected) in cases {
            assert_eq!(decimal(stored).as_deref(), expected, "{stored}");
        }
    }

    #[test]
    fn hostile_xml_is_refused() {
        let doctype = "<?xml version=\"1.0\"?><!DOCTYPE x [<!ENTITY a \"aaaa\">]><x>&a;</x>";
        let unknown_entity = sheet("S", &row(&["&nbsp;"]));
        let mismatched = sheet("S", "<table:table-row></table:table-cell>");
        let deep = format!("{}{}", "<x>".repeat(200), "</x>".repeat(200));
        for content in [&unknown_entity, &mismatched, &deep] {
            assert_eq!(read_body(content).err(), Some(OdsError::Damaged));
        }
        let bytes = build(&[
            File {
                name: "mimetype",
                data: MIMETYPE.as_bytes(),
                deflate: false,
            },
            File {
                name: "content.xml",
                data: doctype.as_bytes(),
                deflate: false,
            },
        ]);
        assert_eq!(
            read(&bytes, None, Limits::FILE).err(),
            Some(OdsError::Damaged)
        );
    }

    #[test]
    fn other_files_get_their_own_reason() {
        let with = |files: &[(&str, &[u8])]| {
            let files: Vec<File<'_>> = files
                .iter()
                .map(|&(name, data)| File {
                    name,
                    data,
                    deflate: false,
                })
                .collect();
            read(&build(&files), None, Limits::FILE).err()
        };
        assert_eq!(
            with(&[
                ("[Content_Types].xml", b"<Types/>"),
                ("xl/workbook.xml", b"<workbook/>")
            ]),
            Some(OdsError::Xlsx)
        );
        assert_eq!(
            with(&[("mimetype", b"application/vnd.oasis.opendocument.text")]),
            Some(OdsError::OtherDocument)
        );
        assert_eq!(with(&[("bild.png", b"")]), Some(OdsError::OtherDocument));
        assert_eq!(
            with(&[
                ("mimetype", MIMETYPE.as_bytes()),
                (
                    "META-INF/manifest.xml",
                    b"<manifest:file-entry><manifest:encryption-data/></manifest:file-entry>"
                ),
                ("content.xml", b"\x8f\x12"),
            ]),
            Some(OdsError::Encrypted)
        );
        assert_eq!(
            with(&[("mimetype", MIMETYPE.as_bytes())]),
            Some(OdsError::Damaged)
        );
        assert_eq!(
            with(&[("mimetype", MIMETYPE.as_bytes()), ("content.xml", b"\xff")]),
            Some(OdsError::Damaged)
        );
        assert_eq!(
            read(b"PK\x03\x04", None, Limits::FILE).err(),
            Some(OdsError::Damaged)
        );
        let small = Limits {
            max_bytes: 100,
            ..Limits::FILE
        };
        assert_eq!(
            read(ODS, None, small).err(),
            Some(OdsError::TooLarge { limit: 100 })
        );
    }
}

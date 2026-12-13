//! Which column of an imported table holds what, and reading every row
//! into a payment.
//!
//! [`suggest`] proposes a [`Mapping`] from the header row and the cells;
//! the user confirms or changes it, and only then does [`read`] turn the
//! rows into entries. Nothing here is applied unseen: a suggestion leaves
//! a part open rather than guess it, and every row that can't be read
//! comes back with its reasons instead of being skipped.

use std::collections::HashSet;

use jiff::civil::Date;

use super::amount::{self, AmountError, NumberFormat};
use super::table::{Delimiter, Row, Table, Value};
use crate::domain::entry::{
    Description, DescriptionError, Entry, EntryKind, PaymentAmount, PaymentAmountError, Reference,
    ReferenceError,
};
use crate::domain::money::Eur;
use crate::german::{self, DateError};

/// A 0-based column index.
pub type Column = usize;

/// Where whether money came in or went out is read from, when one column
/// holds the amount.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindSource {
    /// From the amount's sign: negative is an expense, positive a receipt.
    Sign,
    /// From a column such as "Soll/Haben" (see [`read_kind`]), with
    /// Soll/Haben read the other way round if `reversed`.
    Column { column: Column, reversed: bool },
    /// The same for every row, as in a list of expenses.
    Fixed(EntryKind),
}

/// Where the amounts are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Amounts {
    /// One column of amounts.
    Single { amount: Column, kind: KindSource },
    /// Money going out in one column and money coming in in another, with
    /// exactly one of them filled in each row.
    DebitCredit { debit: Column, credit: Column },
}

/// The columns a description is put together from, in order: one to
/// [`DescriptionColumns::MAX`] different columns, such as the counterparty
/// and then the purpose of a bank transfer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DescriptionColumns(Vec<Column>);

impl DescriptionColumns {
    pub const MAX: usize = 3;

    /// `None` unless there are one to [`Self::MAX`] columns, each once.
    pub fn new(columns: Vec<Column>) -> Option<Self> {
        let distinct = columns.iter().collect::<HashSet<_>>().len() == columns.len();
        ((1..=Self::MAX).contains(&columns.len()) && distinct).then_some(Self(columns))
    }

    pub fn columns(&self) -> &[Column] {
        &self.0
    }

    /// The cells of a row joined by " – ", each read by [`text_in`], with
    /// empty cells left out.
    pub fn text(&self, row: &Row) -> String {
        self.0
            .iter()
            .map(|&column| text_in(row, column))
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" – ")
    }
}

/// A complete, confirmed mapping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mapping {
    /// The index in [`Table::rows`] of the first row to read. Rows before
    /// it, a header and anything above it, are not read.
    pub first_row: usize,
    /// The day the money was paid.
    pub date: Column,
    pub amounts: Amounts,
    pub description: DescriptionColumns,
    /// A column with the document number (Beleg-Nr.), if there is one.
    pub reference: Option<Column>,
    /// A column naming the currency of each row, if there is one.
    pub currency: Option<Column>,
    pub format: NumberFormat,
}

impl Mapping {
    /// How `table` was read with this mapping, as names and text values
    /// for the record kept with an import: columns are numbered from 1 as
    /// the user sees them, and the first row read is named by its line.
    pub fn record(&self, table: &Table) -> Vec<(&'static str, String)> {
        let column = |column: Column| (column + 1).to_string();
        let mut record = vec![
            (
                "delimiter",
                match table.delimiter {
                    Some(Delimiter::Tab) => "tab",
                    Some(Delimiter::Semicolon) => "semicolon",
                    Some(Delimiter::Comma) => "comma",
                    None => "none",
                }
                .to_owned(),
            ),
            (
                "format",
                match self.format {
                    NumberFormat::German => "german",
                    NumberFormat::English => "english",
                }
                .to_owned(),
            ),
            (
                "first_line",
                table
                    .rows
                    .get(self.first_row)
                    .map_or(String::new(), |row| row.line.to_string()),
            ),
            ("date", column(self.date)),
        ];
        match self.amounts {
            Amounts::Single { amount, kind } => {
                record.push(("amount", column(amount)));
                record.push((
                    "kind",
                    match kind {
                        KindSource::Sign => "sign".to_owned(),
                        KindSource::Column { column, reversed } => format!(
                            "column {}{}",
                            column + 1,
                            if reversed { " reversed" } else { "" }
                        ),
                        KindSource::Fixed(EntryKind::Receipt) => "receipt".to_owned(),
                        KindSource::Fixed(EntryKind::Expense) => "expense".to_owned(),
                    },
                ));
            }
            Amounts::DebitCredit { debit, credit } => {
                record.push(("debit", column(debit)));
                record.push(("credit", column(credit)));
            }
        }
        record.push((
            "description",
            self.description
                .columns()
                .iter()
                .map(|&index| column(index))
                .collect::<Vec<_>>()
                .join(","),
        ));
        if let Some(reference) = self.reference {
            record.push(("reference", column(reference)));
        }
        if let Some(currency) = self.currency {
            record.push(("currency", column(currency)));
        }
        record
    }
}

/// What [`suggest`] recognised. Anything it couldn't tell is `None` or
/// empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    /// The index in [`Table::rows`] of the header row.
    pub header: Option<usize>,
    pub date: Option<Column>,
    /// One column of amounts. When there is one, debit and credit
    /// columns are not suggested.
    pub amount: Option<Column>,
    /// Separate columns for money going out and coming in.
    pub debit_credit: Option<(Column, Column)>,
    /// Only for a single amount column.
    pub kind: Option<KindSource>,
    /// The counterparty, if a header names one, then the purpose.
    pub description: Vec<Column>,
    pub reference: Option<Column>,
    pub currency: Option<Column>,
    /// German unless the amounts read only as English.
    pub format: NumberFormat,
    /// Whether the kind column is suggested reversed, or the debit and
    /// credit columns swapped, because every signed amount contradicted
    /// the bank-statement reading of Soll and Haben. The mapping step says
    /// so, as the user has to confirm it.
    pub reversed_by_sign: bool,
}

impl Suggestion {
    /// The first row after the header, or the first row of the table.
    pub fn first_row(&self) -> usize {
        self.header.map_or(0, |header| header + 1)
    }

    /// The suggestion as a mapping, if every part was recognised.
    pub fn mapping(&self) -> Option<Mapping> {
        let amounts = match (self.amount, self.kind, self.debit_credit) {
            (Some(amount), Some(kind), _) => Amounts::Single { amount, kind },
            (None, _, Some((debit, credit))) => Amounts::DebitCredit { debit, credit },
            _ => return None,
        };
        Some(Mapping {
            first_row: self.first_row(),
            date: self.date?,
            amounts,
            description: DescriptionColumns::new(self.description.clone())?,
            reference: self.reference,
            currency: self.currency,
            format: self.format,
        })
    }
}

/// What a column holds, as told by its header.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Role {
    Date,
    Amount,
    Debit,
    Credit,
    Kind,
    Counterparty,
    Description,
    Reference,
    Currency,
}

/// Header names after [`normalise`], with a rank: where two columns
/// fit, the lower rank wins, then the column further left.
///
/// The booking day comes before the value date (Valuta), because the
/// money counts when it is received or paid (§ 11 EStG), which a bank
/// statement shows as the booking day. A booking text such as
/// "LASTSCHRIFT" says less than the purpose of the payment.
const HEADERS: &[(&str, Role, u8)] = &[
    ("datum", Role::Date, 0),
    ("buchungstag", Role::Date, 0),
    ("buchungsdatum", Role::Date, 0),
    ("zahlungsdatum", Role::Date, 0),
    ("date", Role::Date, 0),
    ("bookingdate", Role::Date, 0),
    ("postingdate", Role::Date, 0),
    ("transactiondate", Role::Date, 0),
    ("paymentdate", Role::Date, 0),
    ("valuta", Role::Date, 1),
    ("valutadatum", Role::Date, 1),
    ("wertstellung", Role::Date, 1),
    ("wertstellungsdatum", Role::Date, 1),
    ("valuedate", Role::Date, 1),
    ("betrag", Role::Amount, 0),
    ("umsatz", Role::Amount, 0),
    ("amount", Role::Amount, 0),
    ("soll", Role::Debit, 0),
    ("debit", Role::Debit, 0),
    ("ausgabe", Role::Debit, 0),
    ("ausgaben", Role::Debit, 0),
    ("belastung", Role::Debit, 0),
    ("auszahlung", Role::Debit, 0),
    ("moneyout", Role::Debit, 0),
    ("paidout", Role::Debit, 0),
    ("withdrawal", Role::Debit, 0),
    ("withdrawals", Role::Debit, 0),
    ("haben", Role::Credit, 0),
    ("credit", Role::Credit, 0),
    ("einnahme", Role::Credit, 0),
    ("einnahmen", Role::Credit, 0),
    ("gutschrift", Role::Credit, 0),
    ("einzahlung", Role::Credit, 0),
    ("moneyin", Role::Credit, 0),
    ("paidin", Role::Credit, 0),
    ("deposit", Role::Credit, 0),
    ("deposits", Role::Credit, 0),
    ("sollhaben", Role::Kind, 0),
    ("sh", Role::Kind, 0),
    ("einnahmeausgabe", Role::Kind, 0),
    ("einnahmenausgaben", Role::Kind, 0),
    ("debitcredit", Role::Kind, 0),
    ("creditdebit", Role::Kind, 0),
    ("auftraggeberzahlungsempfaenger", Role::Counterparty, 0),
    ("beguenstigterzahlungspflichtiger", Role::Counterparty, 0),
    ("empfaengerzahlungspflichtiger", Role::Counterparty, 0),
    ("zahlungsempfaenger", Role::Counterparty, 0),
    ("zahlungsempfaengerin", Role::Counterparty, 0),
    ("zahlungspflichtiger", Role::Counterparty, 0),
    ("zahlungspflichtige", Role::Counterparty, 0),
    ("zahlungsbeteiligter", Role::Counterparty, 0),
    ("beguenstigter", Role::Counterparty, 0),
    ("auftraggeber", Role::Counterparty, 0),
    ("empfaenger", Role::Counterparty, 0),
    ("counterparty", Role::Counterparty, 0),
    ("payee", Role::Counterparty, 0),
    ("payer", Role::Counterparty, 0),
    ("verwendungszweck", Role::Description, 0),
    ("vorgangverwendungszweck", Role::Description, 0),
    ("beschreibung", Role::Description, 0),
    ("bezeichnung", Role::Description, 0),
    ("betreff", Role::Description, 0),
    ("zweck", Role::Description, 0),
    ("notiz", Role::Description, 0),
    ("text", Role::Description, 0),
    ("description", Role::Description, 0),
    ("purpose", Role::Description, 0),
    ("details", Role::Description, 0),
    ("memo", Role::Description, 0),
    ("buchungstext", Role::Description, 1),
    ("bookingtext", Role::Description, 1),
    ("belegnr", Role::Reference, 0),
    ("belegnummer", Role::Reference, 0),
    ("beleg", Role::Reference, 0),
    ("rechnungsnr", Role::Reference, 0),
    ("rechnungsnummer", Role::Reference, 0),
    ("invoice", Role::Reference, 0),
    ("invoiceno", Role::Reference, 0),
    ("invoicenumber", Role::Reference, 0),
    ("receiptno", Role::Reference, 0),
    ("receiptnumber", Role::Reference, 0),
    ("waehrung", Role::Currency, 0),
    ("whrg", Role::Currency, 0),
    ("currency", Role::Currency, 0),
];

/// How far down a header row is looked for. Bank exports put an account
/// summary of a few lines above it.
pub const HEADER_SEARCH_ROWS: usize = 30;

/// Lower case, umlauts spelt out, only letters and digits, and a trailing
/// currency such as in "Betrag (EUR)" or "Umsatz in EUR" dropped.
fn normalise(header: &str) -> String {
    let mut out = String::with_capacity(header.len());
    for c in header.chars().flat_map(char::to_lowercase) {
        match c {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            c if c.is_ascii_alphanumeric() => out.push(c),
            _ => {}
        }
    }
    for suffix in ["ineuro", "ineur", "euro", "eur"] {
        if let Some(name) = out.strip_suffix(suffix).filter(|name| !name.is_empty()) {
            return name.to_owned();
        }
    }
    out
}

fn recognise(header: &str) -> Option<(Role, u8)> {
    let name = normalise(header);
    HEADERS
        .iter()
        .find(|(known, _, _)| *known == name)
        .map(|&(_, role, rank)| (role, rank))
}

/// Reads whether money came in or went out from a cell of a kind column.
///
/// Soll/Haben, S/H, Debit/Credit and D/C are read as a bank statement
/// writes them, from the account's side: Soll (debit) is money going out
/// of the account, Haben (credit) money coming in. A ledger that books the
/// bank account as an asset writes them the other way round; `reversed`
/// reads them so. Words that mean the same from both sides, such as
/// Einnahme, Lastschrift or the bank codes DBIT and CRDT, are never
/// reversed.
pub fn read_kind(text: &str, reversed: bool) -> Option<EntryKind> {
    let (kind, reversible) = classify_kind(text)?;
    Some(match (reversed && reversible, kind) {
        (false, kind) => kind,
        (true, EntryKind::Expense) => EntryKind::Receipt,
        (true, EntryKind::Receipt) => EntryKind::Expense,
    })
}

/// The bank-statement reading of a kind cell, and whether it depends on
/// whose side the books are kept from.
fn classify_kind(text: &str) -> Option<(EntryKind, bool)> {
    const SIDED_EXPENSE: &[&str] = &["s", "soll", "d", "debit"];
    const SIDED_RECEIPT: &[&str] = &["h", "haben", "c", "credit"];
    const EXPENSE: &[&str] = &[
        "dbit",
        "ausgabe",
        "ausgaben",
        "belastung",
        "lastschrift",
        "auszahlung",
    ];
    const RECEIPT: &[&str] = &["crdt", "einnahme", "einnahmen", "gutschrift", "einzahlung"];
    let value = normalise(text);
    let value = value.as_str();
    [
        (SIDED_EXPENSE, EntryKind::Expense, true),
        (SIDED_RECEIPT, EntryKind::Receipt, true),
        (EXPENSE, EntryKind::Expense, false),
        (RECEIPT, EntryKind::Receipt, false),
    ]
    .into_iter()
    .find(|(words, _, _)| words.contains(&value))
    .map(|(_, kind, reversible)| (kind, reversible))
}

fn cell(row: &Row, column: Column) -> &str {
    row.cells.get(column).map_or("", |cell| cell.trim())
}

/// The text of a cell with every run of whitespace, line breaks
/// included, made one space. A leading apostrophe before `=`, `+`, `-` or
/// `@` is dropped: spreadsheet exports, SteuerWork's own included, write
/// it so the text isn't run as a formula, and it isn't part of the text.
fn text_in(row: &Row, column: Column) -> String {
    let text = cell(row, column)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    match text.strip_prefix('\'') {
        Some(rest) if rest.starts_with(['=', '+', '-', '@']) => rest.to_owned(),
        _ => text,
    }
}

/// Reads the amount in a cell: the number a spreadsheet document stores
/// behind it, if there is one, else its text in `format`.
fn amount_in(row: &Row, column: Column, format: NumberFormat) -> Result<Eur, AmountError> {
    match row.value(column) {
        Some(Value::Number { decimal, currency }) => {
            amount::read_stored(decimal, currency.as_deref()).map(|amount| amount.value)
        }
        _ => amount::read_amount(cell(row, column), format),
    }
}

/// Reads the date in a cell: the date a spreadsheet document stores
/// behind it, if there is one, else its text.
fn date_in(row: &Row, column: Column) -> Result<Date, DateError> {
    match row.value(column) {
        Some(&Value::Date(date)) => Ok(date),
        _ => german::parse_date(cell(row, column)),
    }
}

/// Proposes a mapping for a table.
///
/// The header row is the first of the top rows that names at least two
/// different kinds of column, one of them a date or an amount. Columns
/// that no header names are guessed from their cells: the leftmost column
/// of dates, the rightmost column of amounts, a column of Soll/Haben-like
/// values, and the remaining column with the most text. Debit and credit
/// columns are only taken from headers. The sign is suggested as the kind
/// only when some amount is negative.
pub fn suggest(table: &Table) -> Suggestion {
    let header = table
        .rows
        .iter()
        .take(HEADER_SEARCH_ROWS)
        .position(is_header);
    let mut best: [Option<(u8, Column)>; 9] = [None; 9];
    // Columns whose header names them are never guessed from their cells,
    // even when another column took their role.
    let mut taken = HashSet::new();
    if let Some(header) = header {
        for (column, text) in table.rows[header].cells.iter().enumerate() {
            if let Some((role, rank)) = recognise(text) {
                taken.insert(column);
                let slot = &mut best[role as usize];
                if slot.is_none_or(|(best_rank, _)| rank < best_rank) {
                    *slot = Some((rank, column));
                }
            }
        }
    }
    let found = |role: Role| best[role as usize].map(|(_, column)| column);
    let mut suggestion = Suggestion {
        header,
        date: found(Role::Date),
        amount: found(Role::Amount),
        debit_credit: None,
        kind: found(Role::Kind).map(|column| KindSource::Column {
            column,
            reversed: false,
        }),
        description: Vec::new(),
        reference: found(Role::Reference),
        currency: found(Role::Currency),
        format: NumberFormat::German,
        reversed_by_sign: false,
    };
    if suggestion.amount.is_none() {
        suggestion.debit_credit = found(Role::Debit).zip(found(Role::Credit));
    }

    let data = &table.rows[suggestion.first_row().min(table.rows.len())..];
    let columns = data.iter().map(|row| row.cells.len()).max().unwrap_or(0);
    let filled = |column: Column| data.iter().any(|row| !cell(row, column).is_empty());
    let all_cells = |column: Column, test: &dyn Fn(&Row, Column) -> bool| {
        filled(column)
            && data
                .iter()
                .all(|row| cell(row, column).is_empty() || test(row, column))
    };

    if suggestion.date.is_none() {
        suggestion.date = (0..columns)
            .filter(|c| !taken.contains(c))
            .find(|&c| all_cells(c, &|row, c| date_in(row, c).is_ok()));
        taken.extend(suggestion.date);
    }
    if suggestion.amount.is_none() && suggestion.debit_credit.is_none() {
        suggestion.amount = (0..columns)
            .rev()
            .filter(|c| !taken.contains(c))
            .find(|&c| all_cells(c, &reads_as_amount));
        taken.extend(suggestion.amount);
    }
    let amount_columns: Vec<Column> = match (suggestion.amount, suggestion.debit_credit) {
        (Some(amount), _) => vec![amount],
        (None, Some((debit, credit))) => vec![debit, credit],
        (None, None) => Vec::new(),
    };
    suggestion.format = suggest_format(data, &amount_columns);
    if let (Some(amount), None) = (suggestion.amount, suggestion.kind) {
        suggestion.kind = (0..columns)
            .filter(|c| !taken.contains(c))
            .find(|&c| all_cells(c, &|row, c| read_kind(cell(row, c), false).is_some()))
            .map(|column| KindSource::Column {
                column,
                reversed: false,
            })
            .or_else(|| {
                data.iter()
                    .filter_map(|row| amount_in(row, amount, suggestion.format).ok())
                    .any(Eur::is_negative)
                    .then_some(KindSource::Sign)
            });
        if let Some(KindSource::Column { column, .. }) = suggestion.kind {
            taken.insert(column);
        }
    }
    reverse_if_every_sign_contradicts(&mut suggestion, data);
    let purpose = found(Role::Description).or_else(|| {
        (0..columns)
            .filter(|c| !taken.contains(c))
            .filter(|&c| !all_cells(c, &reads_as_amount))
            .map(|c| {
                let length: usize = data.iter().map(|row| cell(row, c).chars().count()).sum();
                (length, c)
            })
            .filter(|&(length, _)| length > 0)
            // The longest; the leftmost of equals.
            .min_by_key(|&(length, c)| (std::cmp::Reverse(length), c))
            .map(|(_, c)| c)
    });
    suggestion.description = [found(Role::Counterparty), purpose]
        .into_iter()
        .flatten()
        .collect();
    suggestion
}

/// Reverses the suggested reading of Soll and Haben when amounts carry a
/// sign and every signed row contradicts the bank-statement reading: the
/// file then comes from books kept from the other side. Debit and credit
/// columns are swapped when all negative amounts stand in the credit
/// column.
fn reverse_if_every_sign_contradicts(suggestion: &mut Suggestion, data: &[Row]) {
    let read = |row, column| amount_in(row, column, suggestion.format);
    match (suggestion.amount, suggestion.kind, suggestion.debit_credit) {
        (Some(amount), Some(KindSource::Column { column, .. }), _) => {
            let mut agree = false;
            let mut contradict = false;
            for row in data {
                if let (Ok(value), Some((kind, true))) =
                    (read(row, amount), classify_kind(cell(row, column)))
                    && value != Eur::ZERO
                {
                    let expected = if value.is_negative() {
                        EntryKind::Expense
                    } else {
                        EntryKind::Receipt
                    };
                    agree |= kind == expected;
                    contradict |= kind != expected;
                }
            }
            let signed = data
                .iter()
                .any(|row| read(row, amount).is_ok_and(Eur::is_negative));
            if signed && contradict && !agree {
                suggestion.kind = Some(KindSource::Column {
                    column,
                    reversed: true,
                });
                suggestion.reversed_by_sign = true;
            }
        }
        (None, _, Some((debit, credit))) => {
            let negative_in = |column| {
                data.iter()
                    .any(|row| read(row, column).is_ok_and(Eur::is_negative))
            };
            if negative_in(credit) && !negative_in(debit) {
                suggestion.debit_credit = Some((credit, debit));
                suggestion.reversed_by_sign = true;
            }
        }
        _ => {}
    }
}

fn is_header(row: &Row) -> bool {
    let roles: HashSet<Role> = row
        .cells
        .iter()
        .filter_map(|text| recognise(text))
        .map(|(role, _)| role)
        .collect();
    roles.len() >= 2
        && roles
            .iter()
            .any(|role| matches!(role, Role::Date | Role::Amount | Role::Debit | Role::Credit))
}

fn reads_as_amount(row: &Row, column: Column) -> bool {
    matches!(
        amount_in(row, column, NumberFormat::German),
        Ok(_) | Err(AmountError::OtherFormat)
    )
}

/// English if some amount reads only in English and none only in German.
/// Numbers a spreadsheet document stores don't tell, since they are read
/// in neither.
fn suggest_format(data: &[Row], columns: &[Column]) -> NumberFormat {
    let mut german_only = false;
    let mut english_only = false;
    for row in data {
        for &column in columns {
            if row.value(column).is_some() {
                continue;
            }
            match amount::read_amount(cell(row, column), NumberFormat::German) {
                Err(AmountError::OtherFormat) => english_only = true,
                Ok(_) => {
                    german_only |= amount::read_amount(cell(row, column), NumberFormat::English)
                        == Err(AmountError::OtherFormat);
                }
                Err(_) => {}
            }
        }
    }
    if english_only && !german_only {
        NumberFormat::English
    } else {
        NumberFormat::German
    }
}

/// Why a row can't become a payment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The date cell.
    Date(DateError),
    /// The amount cell, or one of the debit and credit cells.
    Amount(AmountError),
    /// Neither the debit nor the credit cell holds an amount.
    NoAmount,
    /// Both the debit and the credit cell hold an amount.
    TwoAmounts,
    /// An amount of zero.
    Zero,
    /// More than [`PaymentAmount::MAX`].
    TooLarge,
    /// The kind cell holds nothing recognisable as money in or out.
    UnknownKind,
    /// The sign says the opposite of the kind cell, the debit or credit
    /// column or the kind chosen for all rows: a negative amount for money
    /// coming in, or a positive one for money going out in a column that
    /// writes money going out as negative.
    SignContradictsKind,
    /// The currency cell is empty.
    NoCurrency,
    /// The currency cell names something other than the euro.
    NotEuro,
    /// The description cells, put together.
    Description(DescriptionError),
    /// The document number cell.
    Reference(ReferenceError),
}

/// One row read with a mapping.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowReading {
    /// The source line of the row.
    pub line: usize,
    /// The payment, or every reason it couldn't be read, in column order
    /// of date, amount and kind, currency, description, document number.
    pub result: Result<Entry, Vec<Problem>>,
    /// What is worth knowing about where the date and amount came from.
    pub notes: Vec<Note>,
}

/// Where a date or amount read from a spreadsheet document came from,
/// when it isn't simply the value typed into the cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// The date is the stored result of a formula.
    DateFormula,
    /// The amount is the stored result of a formula.
    AmountFormula,
    /// The stored amount had more than two decimal places and was rounded
    /// to cents; this is the exact stored decimal (see
    /// [`amount::read_stored`]).
    Rounded(String),
}

/// An amount column with cells that read only in the other number
/// format. The whole import is refused, because the cells that do read
/// may have been misread too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatConflict {
    /// The source line of the first such cell.
    pub line: usize,
    pub column: Column,
}

/// Reads every row from [`Mapping::first_row`] on. Missing cells at the
/// end of a short row count as empty.
///
/// An amount column with any negative amount is taken to write money
/// going out as negative, so a positive amount in it can't be an expense,
/// whatever the kind cell or the chosen kind says. Otherwise a refund in a
/// list of expenses would silently count as one more expense.
pub fn read(table: &Table, mapping: &Mapping) -> Result<Vec<RowReading>, FormatConflict> {
    let rows = table.rows.get(mapping.first_row..).unwrap_or_default();
    let amount_columns = match mapping.amounts {
        Amounts::Single { amount, .. } => vec![amount],
        Amounts::DebitCredit { debit, credit } => vec![debit, credit],
    };
    let mut signed = HashSet::new();
    for row in rows {
        for &column in &amount_columns {
            match amount_in(row, column, mapping.format) {
                Err(AmountError::OtherFormat) => {
                    return Err(FormatConflict {
                        line: row.line,
                        column,
                    });
                }
                Ok(value) if value.is_negative() => {
                    signed.insert(column);
                }
                _ => {}
            }
        }
    }
    Ok(rows
        .iter()
        .map(|row| RowReading {
            line: row.line,
            result: read_row(row, mapping, &signed),
            notes: notes(row, mapping),
        })
        .collect())
}

/// The notes on the date cell and on the amount cell that holds the
/// amount; with debit and credit columns, that is the one that isn't
/// empty or zero.
fn notes(row: &Row, mapping: &Mapping) -> Vec<Note> {
    let mut notes = Vec::new();
    if row.is_formula(mapping.date) && !cell(row, mapping.date).is_empty() {
        notes.push(Note::DateFormula);
    }
    let columns = match mapping.amounts {
        Amounts::Single { amount, .. } => vec![amount],
        Amounts::DebitCredit { debit, credit } => [debit, credit]
            .into_iter()
            .filter(|&column| {
                amount_in(row, column, mapping.format).is_ok_and(|value| !value.is_zero())
            })
            .collect(),
    };
    for column in columns {
        if cell(row, column).is_empty() && row.value(column).is_none() {
            continue;
        }
        if row.is_formula(column) && !notes.contains(&Note::AmountFormula) {
            notes.push(Note::AmountFormula);
        }
        if let Some(Value::Number { decimal, currency }) = row.value(column)
            && amount::read_stored(decimal, currency.as_deref()).is_ok_and(|amount| amount.rounded)
        {
            notes.push(Note::Rounded(decimal.clone()));
        }
    }
    notes
}

fn read_row(row: &Row, mapping: &Mapping, signed: &HashSet<Column>) -> Result<Entry, Vec<Problem>> {
    let mut problems = Vec::new();
    let date = date_in(row, mapping.date)
        .map_err(|error| problems.push(Problem::Date(error)))
        .ok();
    let payment = read_payment(row, mapping, signed)
        .map_err(|found| problems.extend(found))
        .ok();
    if let Some(column) = mapping.currency {
        let currency = cell(row, column);
        if currency.is_empty() {
            problems.push(Problem::NoCurrency);
        } else if !(currency.eq_ignore_ascii_case("EUR") || currency == "€") {
            problems.push(Problem::NotEuro);
        }
    }
    let description = Description::parse(&mapping.description.text(row))
        .map_err(|error| problems.push(Problem::Description(error)))
        .ok();
    let reference = mapping
        .reference
        .map_or(Ok(None), |column| {
            Reference::parse_optional(&text_in(row, column))
        })
        .map_err(|error| problems.push(Problem::Reference(error)))
        .ok();
    match (date, payment, description, reference) {
        (Some(paid_on), Some((kind, amount)), Some(description), Some(reference))
            if problems.is_empty() =>
        {
            Ok(Entry {
                reference,
                kind,
                paid_on,
                amount,
                description: Some(description),
            })
        }
        _ => Err(problems),
    }
}

/// The kind and amount of a row. `signed` holds the amount columns that
/// write money going out as negative.
fn read_payment(
    row: &Row,
    mapping: &Mapping,
    signed: &HashSet<Column>,
) -> Result<(EntryKind, PaymentAmount), Vec<Problem>> {
    let read = |column| amount_in(row, column, mapping.format);
    let (kind, signed_amount, column) = match mapping.amounts {
        Amounts::Single { amount, kind } => {
            let signed = read(amount).map_err(Problem::Amount);
            let kind = match kind {
                KindSource::Sign => match signed {
                    Ok(value) if value.is_negative() => Ok(EntryKind::Expense),
                    Ok(value) if value == Eur::ZERO => return Err(vec![Problem::Zero]),
                    Ok(_) => Ok(EntryKind::Receipt),
                    Err(problem) => return Err(vec![problem]),
                },
                KindSource::Column { column, reversed } => {
                    read_kind(cell(row, column), reversed).ok_or(Problem::UnknownKind)
                }
                KindSource::Fixed(kind) => Ok(kind),
            };
            match (kind, signed) {
                (Ok(kind), Ok(signed)) => (kind, signed, amount),
                (kind, signed) => {
                    return Err([signed.err(), kind.err()].into_iter().flatten().collect());
                }
            }
        }
        Amounts::DebitCredit { debit, credit } => {
            let side = |column| match read(column) {
                Err(AmountError::Empty) => Ok(None),
                Ok(value) if value == Eur::ZERO => Ok(None),
                Ok(value) => Ok(Some(value)),
                Err(error) => Err(Problem::Amount(error)),
            };
            match (side(debit), side(credit)) {
                (Ok(Some(value)), Ok(None)) => (EntryKind::Expense, value, debit),
                (Ok(None), Ok(Some(value))) => (EntryKind::Receipt, value, credit),
                (Ok(None), Ok(None)) => return Err(vec![Problem::NoAmount]),
                (Ok(Some(_)), Ok(Some(_))) => return Err(vec![Problem::TwoAmounts]),
                (debit, credit) => {
                    return Err([debit.err(), credit.err()].into_iter().flatten().collect());
                }
            }
        }
    };
    let negative = signed_amount.is_negative();
    let contradicts = match kind {
        EntryKind::Receipt => negative,
        EntryKind::Expense => signed.contains(&column) && !negative,
    };
    if contradicts {
        return Err(vec![Problem::SignContradictsKind]);
    }
    let magnitude = if negative {
        signed_amount
            .checked_neg()
            .map_err(|_| vec![Problem::TooLarge])?
    } else {
        signed_amount
    };
    let amount = PaymentAmount::new(magnitude).map_err(|error| {
        vec![match error {
            PaymentAmountError::NotPositive => Problem::Zero,
            PaymentAmountError::TooLarge => Problem::TooLarge,
        }]
    })?;
    Ok((kind, amount))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::table::{self, CellValue, Limits};

    fn table(text: &str) -> Table {
        table::parse(text, Limits::PASTE).expect("synthetic table")
    }

    /// Tab-separated without detection, which would pick the comma of
    /// German amounts in short tables with a ragged row.
    fn tsv(text: &str) -> Table {
        table::parse_with(text, Some(table::Delimiter::Tab), Limits::PASTE)
            .expect("synthetic table")
    }

    fn date(year: i16, month: i8, day: i8) -> jiff::civil::Date {
        jiff::civil::date(year, month, day)
    }

    /// The payments read, as (kind, date, cents, description).
    fn entries(readings: &[RowReading]) -> Vec<(EntryKind, jiff::civil::Date, i64, &str)> {
        readings
            .iter()
            .map(|reading| {
                let entry = reading.result.as_ref().expect("every row reads");
                (
                    entry.kind,
                    entry.paid_on,
                    entry.amount.get().cents(),
                    entry.description.as_ref().unwrap().as_str(),
                )
            })
            .collect()
    }

    fn problems(readings: &[RowReading]) -> Vec<(usize, Vec<Problem>)> {
        readings
            .iter()
            .filter_map(|reading| match &reading.result {
                Ok(_) => None,
                Err(problems) => Some((reading.line, problems.clone())),
            })
            .collect()
    }

    use EntryKind::{Expense, Receipt};

    #[test]
    fn the_record_names_columns_and_lines_as_the_user_sees_them() {
        let bank = table(
            "Konto;DE00 0000\n\nBuchungstag;Empfänger;Zweck;Umsatz;S/H;Währung\n\
             02.03.2026;Muster GmbH;Rechnung 7;1.200,00;H;EUR\n",
        );
        let mapping = Mapping {
            first_row: 2,
            date: 0,
            amounts: Amounts::Single {
                amount: 3,
                kind: KindSource::Column {
                    column: 4,
                    reversed: true,
                },
            },
            description: DescriptionColumns::new(vec![1, 2]).unwrap(),
            reference: None,
            currency: Some(5),
            format: NumberFormat::German,
        };
        let record = mapping.record(&bank);
        let expected = [
            ("delimiter", "semicolon"),
            ("format", "german"),
            ("first_line", "4"),
            ("date", "1"),
            ("amount", "4"),
            ("kind", "column 5 reversed"),
            ("description", "2,3"),
            ("currency", "6"),
        ];
        assert_eq!(
            record
                .iter()
                .map(|(name, value)| (*name, value.as_str()))
                .collect::<Vec<_>>(),
            expected
        );

        let split = Mapping {
            amounts: Amounts::DebitCredit {
                debit: 3,
                credit: 4,
            },
            currency: None,
            format: NumberFormat::English,
            ..mapping
        };
        let record = split.record(&bank);
        assert!(record.contains(&("debit", "4".to_owned())));
        assert!(record.contains(&("credit", "5".to_owned())));
        assert!(record.contains(&("format", "english".to_owned())));
        assert!(
            !record
                .iter()
                .any(|(name, _)| *name == "kind" || *name == "currency")
        );
    }

    #[test]
    fn reads_a_spreadsheet_paste_without_header_by_its_cells() {
        let table = table(
            "15.01.2026\tWebsite Beispiel\t1.200,00\n\
             03.02.2026\tLaptoptasche\t-49,90\n",
        );
        let suggestion = suggest(&table);
        assert_eq!(
            suggestion,
            Suggestion {
                header: None,
                date: Some(0),
                amount: Some(2),
                debit_credit: None,
                kind: Some(KindSource::Sign),
                description: vec![1],
                reference: None,
                currency: None,
                format: NumberFormat::German,
                reversed_by_sign: false,
            }
        );
        let mapping = suggestion.mapping().expect("complete");
        assert_eq!(mapping.first_row, 0);
        assert_eq!(
            entries(&read(&table, &mapping).unwrap()),
            [
                (Receipt, date(2026, 1, 15), 120_000, "Website Beispiel"),
                (Expense, date(2026, 2, 3), 4990, "Laptoptasche"),
            ]
        );
    }

    #[test]
    fn leaves_the_kind_open_when_no_amount_is_negative() {
        let table = table(
            "Datum\tWofür\tBetrag\n\
             10.03.2026\tBüromaterial\t12,50\n\
             11.03.2026\tPorto\t3,70\n",
        );
        let suggestion = suggest(&table);
        assert_eq!(suggestion.header, Some(0));
        assert_eq!(suggestion.kind, None);
        assert_eq!(suggestion.mapping(), None);
        // A list of expenses: the user chooses the kind for all rows.
        let mapping = Mapping {
            amounts: Amounts::Single {
                amount: 2,
                kind: KindSource::Fixed(Expense),
            },
            ..Suggestion {
                kind: Some(KindSource::Sign),
                ..suggestion
            }
            .mapping()
            .unwrap()
        };
        assert_eq!(mapping.description.columns(), [1], "guessed from the cells");
        assert_eq!(
            entries(&read(&table, &mapping).unwrap()),
            [
                (Expense, date(2026, 3, 10), 1250, "Büromaterial"),
                (Expense, date(2026, 3, 11), 370, "Porto"),
            ]
        );
    }

    #[test]
    fn reads_a_german_bank_export_with_account_summary_and_soll_haben() {
        let table = table(
            "\"Umsatzanzeige\";\"Erstellt am 03.12.2026\"\n\
             \"Kontonummer:\";\"1234567890\"\n\
             \"Zeitraum:\";\"01.01.2026 - 31.03.2026\"\n\
             \n\
             \"Buchungstag\";\"Valuta\";\"Auftraggeber/Zahlungsempfänger\";\"Buchungstext\";\"Vorgang/Verwendungszweck\";\"Währung\";\"Umsatz\";\" \"\n\
             \"02.01.2026\";\"03.01.2026\";\"Beispiel AG\";\"GUTSCHRIFT\";\"Rechnung 2026-001\";\"EUR\";\"1.190,00\";\"H\"\n\
             \"05.01.2026\";\"05.01.2026\";\"Hosting GmbH\";\"LASTSCHRIFT\";\"Server Januar\";\"EUR\";\"59,90\";\"S\"\n",
        );
        let suggestion = suggest(&table);
        assert_eq!(
            suggestion,
            Suggestion {
                header: Some(3),
                date: Some(0),
                amount: Some(6),
                debit_credit: None,
                kind: Some(KindSource::Column {
                    column: 7,
                    reversed: false
                }),
                description: vec![2, 4],
                reference: None,
                currency: Some(5),
                format: NumberFormat::German,
                reversed_by_sign: false,
            },
            "booking day over value date, counterparty and purpose over booking text, S/H column found by its cells"
        );
        let readings = read(&table, &suggestion.mapping().unwrap()).unwrap();
        assert_eq!(readings.iter().map(|r| r.line).collect::<Vec<_>>(), [6, 7]);
        assert_eq!(
            entries(&readings),
            [
                (
                    Receipt,
                    date(2026, 1, 2),
                    119_000,
                    "Beispiel AG – Rechnung 2026-001"
                ),
                (
                    Expense,
                    date(2026, 1, 5),
                    5990,
                    "Hosting GmbH – Server Januar"
                ),
            ]
        );
    }

    #[test]
    fn reads_separate_debit_and_credit_columns() {
        let table = table(
            "Datum;Beschreibung;Soll;Haben\n\
             10.03.2026;Miete Büro;-500,00;\n\
             15.03.2026;Rechnung 7;0,00;1.000,00\n\
             20.03.2026;Kontoführung;-4,90;\n",
        );
        let suggestion = suggest(&table);
        assert_eq!(suggestion.amount, None);
        assert_eq!(suggestion.debit_credit, Some((2, 3)));
        assert_eq!(suggestion.kind, None);
        assert_eq!(
            entries(&read(&table, &suggestion.mapping().unwrap()).unwrap()),
            [
                (Expense, date(2026, 3, 10), 50_000, "Miete Büro"),
                (Receipt, date(2026, 3, 15), 100_000, "Rechnung 7"),
                (Expense, date(2026, 3, 20), 490, "Kontoführung"),
            ]
        );
    }

    #[test]
    fn reads_the_document_number_from_its_column() {
        let table = table(
            "Datum;Beleg-Nr.;Beschreibung;Betrag\n\
             02.01.2026;RE-2026-01;Honorar;1.000,00\n\
             03.01.2026;;Porto;-4,90\n\
             04.01.2026;'=7;'=SUMME(A1);-1,00\n",
        );
        let suggestion = suggest(&table);
        assert_eq!(suggestion.reference, Some(1));
        assert_eq!(suggestion.description, [2], "not taken for the description");
        let mapping = suggestion.mapping().unwrap();
        assert!(
            mapping
                .record(&table)
                .contains(&("reference", "2".to_owned()))
        );
        let read: Vec<(Option<String>, String)> = read(&table, &mapping)
            .unwrap()
            .into_iter()
            .map(|row| {
                let entry = row.result.unwrap();
                (
                    entry.reference.map(|r| r.as_str().to_owned()),
                    entry.description.unwrap().as_str().to_owned(),
                )
            })
            .collect();
        // An empty cell is no document number; the apostrophe an export
        // writes before a formula sign is dropped.
        assert_eq!(
            read,
            [
                (Some("RE-2026-01".to_owned()), "Honorar".to_owned()),
                (None, "Porto".to_owned()),
                (Some("=7".to_owned()), "=SUMME(A1)".to_owned()),
            ]
        );
    }

    #[test]
    fn refuses_a_document_number_longer_than_an_entry_allows() {
        let long = "x".repeat(Reference::MAX_CHARS + 1);
        let table = table(&format!(
            "Datum;Beleg;Text;Betrag\n01.02.2026;{long};Papier;-5,00\n"
        ));
        let mapping = suggest(&table).mapping().unwrap();
        assert_eq!(
            problems(&read(&table, &mapping).unwrap()),
            [(2, vec![Problem::Reference(ReferenceError::TooLong)])]
        );
    }

    #[test]
    fn reads_an_english_export() {
        let table = table(
            "Date,Description,Amount (EUR),Currency\n\
             2026-01-15,Invoice 12,\"1,200.00\",EUR\n\
             2026-01-20,Software subscription,-49.90,EUR\n",
        );
        let suggestion = suggest(&table);
        assert_eq!(suggestion.format, NumberFormat::English);
        assert_eq!(suggestion.kind, Some(KindSource::Sign));
        assert_eq!(suggestion.currency, Some(3));
        assert_eq!(
            entries(&read(&table, &suggestion.mapping().unwrap()).unwrap()),
            [
                (Receipt, date(2026, 1, 15), 120_000, "Invoice 12"),
                (Expense, date(2026, 1, 20), 4990, "Software subscription"),
            ]
        );
    }

    #[test]
    fn recognises_headers_however_they_are_written() {
        for (header, role) in [
            ("Buchungstag", Role::Date),
            ("BUCHUNGSDATUM", Role::Date),
            ("Booking date", Role::Date),
            ("Betrag (€)", Role::Amount),
            ("Betrag (EUR)", Role::Amount),
            ("Umsatz in EUR", Role::Amount),
            ("Soll/Haben", Role::Kind),
            ("S/H", Role::Kind),
            ("Währung", Role::Currency),
            ("Waehrung", Role::Currency),
            ("Beleg-Nr.", Role::Reference),
            ("Rechnungsnummer", Role::Reference),
            ("Invoice No.", Role::Reference),
            ("Verwendungszweck", Role::Description),
            (" Beschreibung ", Role::Description),
            ("Auftraggeber/Zahlungsempfänger", Role::Counterparty),
            ("Beguenstigter/Zahlungspflichtiger", Role::Counterparty),
            ("Zahlungsempfänger*in", Role::Counterparty),
            ("Payee", Role::Counterparty),
        ] {
            assert_eq!(
                recognise(header).map(|(role, _)| role),
                Some(role),
                "{header}"
            );
        }
        for header in ["", "EUR", "Saldo", "Kontostand", "Belegdatum", "IBAN"] {
            assert_eq!(recognise(header), None, "{header}");
        }
    }

    #[test]
    fn does_not_take_a_preamble_line_for_the_header() {
        // One recognised name is not enough, and neither are two that name
        // neither a date nor an amount.
        let table = table(
            "Datum;03.12.2026\n\
             Text;Währung\n\
             01.02.2026;Beratung;100,00\n",
        );
        assert_eq!(suggest(&table).header, None);
    }

    #[test]
    fn suggests_german_when_the_cells_do_not_decide() {
        let table = table("01.02.2026;A;100\n02.02.2026;B;-25\n");
        assert_eq!(suggest(&table).format, NumberFormat::German);
        let mixed = table_with_amounts(&["12,50", "12.50"]);
        assert_eq!(suggest(&mixed).format, NumberFormat::German);
    }

    fn table_with_amounts(amounts: &[&str]) -> Table {
        let text: String = amounts
            .iter()
            .enumerate()
            .map(|(i, amount)| format!("0{}.01.2026\tPosten {i}\t{amount}\n", i + 1))
            .collect();
        table(&text)
    }

    fn mapping(kind: KindSource) -> Mapping {
        Mapping {
            first_row: 0,
            date: 0,
            amounts: Amounts::Single { amount: 2, kind },
            description: DescriptionColumns::new(vec![1]).unwrap(),
            reference: None,
            currency: None,
            format: NumberFormat::German,
        }
    }

    #[test]
    fn refuses_the_whole_import_when_amounts_read_only_in_the_other_format() {
        let table = table_with_amounts(&["1.500", "12,50", "12.50", "3"]);
        assert_eq!(
            read(&table, &mapping(KindSource::Sign)),
            Err(FormatConflict { line: 3, column: 2 })
        );
        let english = Mapping {
            format: NumberFormat::English,
            ..mapping(KindSource::Sign)
        };
        assert_eq!(
            read(&table, &english),
            Err(FormatConflict { line: 1, column: 2 })
        );
    }

    #[test]
    fn gives_every_reason_a_row_cannot_be_read() {
        let table = table(
            "15.01.26\tA\t10,00\n\
             31.04.2026\t\tabc\n\
             01.02.2026\tB\t0,00\n\
             01.02.2026\tC\t12,50 USD\n\
             01.02.2026\t=HYPERLINK(\"x\")\t=1+2\n\
             01.02.2026\tD\t1.000.000.000,00\n",
        );
        let readings = read(&table, &mapping(KindSource::Sign)).unwrap();
        assert_eq!(
            problems(&readings),
            [
                (1, vec![Problem::Date(DateError::Format)]),
                (
                    2,
                    vec![
                        Problem::Date(DateError::NoSuchDay),
                        Problem::Amount(AmountError::Format),
                        Problem::Description(DescriptionError::Empty),
                    ]
                ),
                (3, vec![Problem::Zero]),
                (4, vec![Problem::Amount(AmountError::NotEuro)]),
                (5, vec![Problem::Amount(AmountError::Format)]),
                (6, vec![Problem::TooLarge]),
            ]
        );
    }

    #[test]
    fn keeps_a_formula_like_description_as_text() {
        let table = table("01.02.2026\t=HYPERLINK(\"x\")\t-5,00\n");
        assert_eq!(
            entries(&read(&table, &mapping(KindSource::Sign)).unwrap()),
            [(Expense, date(2026, 2, 1), 500, "=HYPERLINK(\"x\")")]
        );
    }

    #[test]
    fn refuses_a_description_longer_than_an_entry_allows() {
        let long = "x".repeat(Description::MAX_CHARS + 1);
        let table = table(&format!("01.02.2026\t{long}\t5,00\n"));
        assert_eq!(
            problems(&read(&table, &mapping(KindSource::Fixed(Expense))).unwrap()),
            [(1, vec![Problem::Description(DescriptionError::TooLong)])]
        );
    }

    #[test]
    fn checks_the_kind_against_the_sign() {
        let table = table(
            "01.02.2026\tA\t-5,00\tH\n\
             01.02.2026\tB\t-5,00\tS\n\
             01.02.2026\tC\t5,00\tX\n\
             01.02.2026\tD\tabc\t\n\
             01.02.2026\tE\t5,00\tS\n",
        );
        let readings = read(
            &table,
            &mapping(KindSource::Column {
                column: 3,
                reversed: false,
            }),
        )
        .unwrap();
        assert_eq!(
            problems(&readings),
            [
                (1, vec![Problem::SignContradictsKind]),
                (3, vec![Problem::UnknownKind]),
                (
                    4,
                    vec![Problem::Amount(AmountError::Format), Problem::UnknownKind]
                ),
                (5, vec![Problem::SignContradictsKind]),
            ]
        );
        assert_eq!(readings[1].result.as_ref().unwrap().kind, Expense);
    }

    #[test]
    fn refuses_a_refund_in_a_list_of_expenses() {
        let table = tsv("01.02.2026\tPorto\t-3,70\n\
             02.02.2026\tErstattung Porto\t3,70\n");
        assert_eq!(
            problems(&read(&table, &mapping(KindSource::Fixed(Expense))).unwrap()),
            [(2, vec![Problem::SignContradictsKind])]
        );
        assert_eq!(
            problems(&read(&table, &mapping(KindSource::Fixed(Receipt))).unwrap()),
            [(1, vec![Problem::SignContradictsKind])]
        );
        let unsigned = tsv("01.02.2026\tPorto\t3,70\n");
        assert_eq!(
            entries(&read(&unsigned, &mapping(KindSource::Fixed(Expense))).unwrap()),
            [(Expense, date(2026, 2, 1), 370, "Porto")]
        );
    }

    #[test]
    fn reads_kinds_as_a_bank_statement_writes_them() {
        for text in ["S", "soll", "Debit", "DBIT", "Ausgabe", "Lastschrift", "d"] {
            assert_eq!(read_kind(text, false), Some(Expense), "{text}");
        }
        for text in [
            "H",
            "Haben",
            "credit",
            "CRDT",
            "Einnahme",
            "Gutschrift",
            "C",
        ] {
            assert_eq!(read_kind(text, false), Some(Receipt), "{text}");
        }
        for text in ["", "-", "+", "Überweisung", "SH", "ja"] {
            assert_eq!(read_kind(text, false), None, "{text}");
        }
    }

    #[test]
    fn reverses_only_the_words_that_depend_on_the_side() {
        for (text, reversed) in [
            ("S", Receipt),
            ("Soll", Receipt),
            ("Debit", Receipt),
            ("d", Receipt),
            ("H", Expense),
            ("Haben", Expense),
            ("Credit", Expense),
            ("c", Expense),
            ("DBIT", Expense),
            ("Lastschrift", Expense),
            ("Ausgabe", Expense),
            ("CRDT", Receipt),
            ("Gutschrift", Receipt),
            ("Einnahme", Receipt),
        ] {
            assert_eq!(read_kind(text, true), Some(reversed), "{text}");
        }
    }

    #[test]
    fn suggests_reversing_soll_haben_when_every_sign_contradicts_it() {
        let ledger = table(
            "Datum;Text;Betrag;S/H\n\
             01.02.2026;Rechnung 1;1.000,00;S\n\
             03.02.2026;Miete;-500,00;H\n\
             04.02.2026;Gutschrift ohne Seite;0,00;H\n",
        );
        let suggestion = suggest(&ledger);
        assert!(suggestion.reversed_by_sign);
        assert_eq!(
            suggestion.kind,
            Some(KindSource::Column {
                column: 3,
                reversed: true
            })
        );
        let readings = read(&ledger, &suggestion.mapping().unwrap()).unwrap();
        assert_eq!(readings[0].result.as_ref().unwrap().kind, Receipt);
        assert_eq!(readings[1].result.as_ref().unwrap().kind, Expense);

        // One agreeing row is enough to keep the bank reading: then the
        // contradicting rows are refused one by one instead.
        let mixed = table(
            "Datum;Text;Betrag;S/H\n\
             01.02.2026;A;1.000,00;S\n\
             03.02.2026;B;-500,00;S\n",
        );
        let suggestion = suggest(&mixed);
        assert!(!suggestion.reversed_by_sign);
        assert_eq!(
            suggestion.kind,
            Some(KindSource::Column {
                column: 3,
                reversed: false
            })
        );

        // Without any negative amount the sign says nothing.
        let unsigned = table("Datum;Text;Betrag;S/H\n01.02.2026;A;1.000,00;S\n");
        assert!(!suggest(&unsigned).reversed_by_sign);

        // Words that don't depend on the side are no evidence either.
        let words = table("Datum;Text;Betrag;Art\n01.02.2026;A;-5,00;Gutschrift\n");
        let suggestion = suggest(&words);
        assert_eq!(
            suggestion.kind,
            Some(KindSource::Column {
                column: 3,
                reversed: false
            }),
            "found by its cells"
        );
        assert!(!suggestion.reversed_by_sign);
    }

    #[test]
    fn suggests_swapping_debit_and_credit_when_the_signs_say_so() {
        let swapped = table(
            "Datum;Beschreibung;Soll;Haben\n\
             10.03.2026;Rechnung 7;1.000,00;\n\
             15.03.2026;Miete;;-500,00\n",
        );
        let suggestion = suggest(&swapped);
        assert!(suggestion.reversed_by_sign);
        assert_eq!(suggestion.debit_credit, Some((3, 2)));
        assert_eq!(
            entries(&read(&swapped, &suggestion.mapping().unwrap()).unwrap()),
            [
                (Receipt, date(2026, 3, 10), 100_000, "Rechnung 7"),
                (Expense, date(2026, 3, 15), 50_000, "Miete"),
            ]
        );
    }

    #[test]
    fn needs_exactly_one_of_debit_and_credit() {
        let table = table(
            "01.02.2026\tA\t\t\n\
             01.02.2026\tB\t5,00\t5,00\n\
             01.02.2026\tC\t\t-5,00\n\
             01.02.2026\tD\tx\ty\n\
             01.02.2026\tE\t0,00\t0\n",
        );
        let mapping = Mapping {
            amounts: Amounts::DebitCredit {
                debit: 2,
                credit: 3,
            },
            ..mapping(KindSource::Sign)
        };
        assert_eq!(
            problems(&read(&table, &mapping).unwrap()),
            [
                (1, vec![Problem::NoAmount]),
                (2, vec![Problem::TwoAmounts]),
                (3, vec![Problem::SignContradictsKind]),
                (
                    4,
                    vec![
                        Problem::Amount(AmountError::Format),
                        Problem::Amount(AmountError::Format)
                    ]
                ),
                (5, vec![Problem::NoAmount]),
            ]
        );
    }

    #[test]
    fn refuses_rows_in_another_or_no_currency() {
        let table = tsv("01.02.2026\tA\t5,00\tEUR\n\
             01.02.2026\tB\t5,00\t€\n\
             01.02.2026\tC\t5,00\tUSD\n\
             01.02.2026\tD\t5,00\t\n\
             01.02.2026\tE\t5,00\n");
        let mapping = Mapping {
            currency: Some(3),
            ..mapping(KindSource::Fixed(Expense))
        };
        assert_eq!(
            problems(&read(&table, &mapping).unwrap()),
            [
                (3, vec![Problem::NotEuro]),
                (4, vec![Problem::NoCurrency]),
                (5, vec![Problem::NoCurrency]),
            ]
        );
    }

    #[test]
    fn reads_nothing_above_the_first_row() {
        let table = table("Kopf\tx\ty\n01.02.2026\tA\t5,00\n");
        let mapping = Mapping {
            first_row: 1,
            ..mapping(KindSource::Fixed(Expense))
        };
        let readings = read(&table, &mapping).unwrap();
        assert_eq!(readings.len(), 1);
        assert_eq!(readings[0].line, 2);
        let past_the_end = Mapping {
            first_row: 9,
            ..mapping
        };
        assert_eq!(read(&table, &past_the_end), Ok(Vec::new()));
    }

    #[test]
    fn puts_a_description_together_from_several_columns() {
        let table = tsv(
            "01.02.2026\tBeispiel AG\t5,00\t\"Rechnung   2026-001\n SVWZ+Beratung\"\n\
             02.02.2026\t\t5,00\tKontoführung\n\
             03.02.2026\tHosting GmbH\t5,00\t \n\
             04.02.2026\t\t5,00\t\n",
        );
        let mapping = Mapping {
            description: DescriptionColumns::new(vec![1, 3]).unwrap(),
            ..mapping(KindSource::Fixed(Expense))
        };
        let readings = read(&table, &mapping).unwrap();
        let descriptions: Vec<_> = readings
            .iter()
            .map(|reading| {
                reading
                    .result
                    .as_ref()
                    .map(|entry| entry.description.as_ref().unwrap().as_str().to_owned())
                    .map_err(Clone::clone)
            })
            .collect();
        assert_eq!(
            descriptions,
            [
                Ok("Beispiel AG – Rechnung 2026-001 SVWZ+Beratung".to_owned()),
                Ok("Kontoführung".to_owned()),
                Ok("Hosting GmbH".to_owned()),
                Err(vec![Problem::Description(DescriptionError::Empty)]),
            ]
        );
    }

    #[test]
    fn takes_one_to_three_different_description_columns() {
        assert!(DescriptionColumns::new(vec![]).is_none());
        assert!(DescriptionColumns::new(vec![2, 2]).is_none());
        assert!(DescriptionColumns::new(vec![0, 1, 2, 3]).is_none());
        assert_eq!(
            DescriptionColumns::new(vec![4, 0, 2]).unwrap().columns(),
            [4, 0, 2],
            "in the order chosen"
        );
    }
    fn number(column: Column, decimal: &str, formula: bool) -> CellValue {
        CellValue {
            column,
            value: Some(Value::Number {
                decimal: decimal.to_owned(),
                currency: None,
            }),
            formula,
        }
    }

    fn date_value(column: Column, date: jiff::civil::Date, formula: bool) -> CellValue {
        CellValue {
            column,
            value: Some(Value::Date(date)),
            formula,
        }
    }

    /// A row as a spreadsheet document gives it: the text each cell shows,
    /// and the values stored behind some of them.
    fn sheet_row(line: usize, cells: &[&str], values: Vec<CellValue>) -> Row {
        Row {
            line,
            cells: cells.iter().map(|&cell| cell.to_owned()).collect(),
            values,
        }
    }

    #[test]
    fn stored_values_count_rather_than_what_the_cells_show() {
        // A date shown with a two-digit year, an amount shown rounded and
        // in English: the stored values read anyway, in either format.
        let sheet = Table {
            delimiter: None,
            rows: vec![
                sheet_row(1, &["Datum", "Zweck", "Betrag"], Vec::new()),
                sheet_row(
                    2,
                    &["01.03.26", "Papier", "-1,234.57"],
                    vec![
                        date_value(0, date(2026, 3, 1), false),
                        number(2, "-1234.5678", true),
                    ],
                ),
                sheet_row(
                    3,
                    &["2026-03-02", "Honorar", "500"],
                    vec![
                        date_value(0, date(2026, 3, 2), true),
                        number(2, "500", false),
                    ],
                ),
            ],
        };
        let suggestion = suggest(&sheet);
        assert_eq!(
            (suggestion.date, suggestion.amount),
            (Some(0), Some(2)),
            "found by their headers"
        );
        let unnamed = Table {
            delimiter: None,
            rows: sheet.rows[1..].to_vec(),
        };
        let suggestion = suggest(&unnamed);
        assert_eq!((suggestion.date, suggestion.amount), (Some(0), Some(2)));
        assert_eq!(suggestion.format, NumberFormat::German);
        for format in [NumberFormat::German, NumberFormat::English] {
            let mapping = Mapping {
                first_row: 1,
                format,
                ..mapping(KindSource::Sign)
            };
            let readings = read(&sheet, &mapping).unwrap();
            assert_eq!(
                entries(&readings),
                [
                    (Expense, date(2026, 3, 1), 123_457, "Papier"),
                    (Receipt, date(2026, 3, 2), 50_000, "Honorar"),
                ]
            );
            assert_eq!(
                readings[0].notes,
                [Note::AmountFormula, Note::Rounded("-1234.5678".to_owned())]
            );
            assert_eq!(readings[1].notes, [Note::DateFormula]);
        }
    }

    #[test]
    fn stored_amounts_in_another_currency_are_refused() {
        let sheet = Table {
            delimiter: None,
            rows: vec![sheet_row(
                1,
                &["01.03.2026", "Lizenz", "12,50 $"],
                vec![CellValue {
                    column: 2,
                    value: Some(Value::Number {
                        decimal: "12.5".to_owned(),
                        currency: Some("USD".to_owned()),
                    }),
                    formula: false,
                }],
            )],
        };
        let readings = read(&sheet, &mapping(KindSource::Fixed(Expense))).unwrap();
        assert_eq!(
            problems(&readings),
            [(1, vec![Problem::Amount(AmountError::NotEuro)])]
        );
    }

    #[test]
    fn notes_name_only_the_debit_or_credit_cell_that_holds_the_amount() {
        let sheet = Table {
            delimiter: None,
            rows: vec![sheet_row(
                4,
                &["01.03.2026", "Miete", "0,00", "800,00"],
                vec![number(2, "0", true), number(3, "800.004", true)],
            )],
        };
        let mapping = Mapping {
            amounts: Amounts::DebitCredit {
                debit: 2,
                credit: 3,
            },
            ..mapping(KindSource::Sign)
        };
        let readings = read(&sheet, &mapping).unwrap();
        assert_eq!(
            entries(&readings),
            [(Receipt, date(2026, 3, 1), 80_000, "Miete")]
        );
        assert_eq!(
            readings[0].notes,
            [Note::AmountFormula, Note::Rounded("800.004".to_owned())]
        );
    }

    #[test]
    fn text_has_no_notes() {
        let readings = read(
            &table_with_amounts(&["12,50"]),
            &mapping(KindSource::Fixed(Expense)),
        )
        .unwrap();
        assert!(readings[0].notes.is_empty());
    }
}

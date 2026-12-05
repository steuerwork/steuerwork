//! Getting records in from spreadsheets, CSV files and the clipboard.
//!
//! Every source first becomes the same [`table::Table`] of text cells with
//! their source lines. [`mapping`] then proposes which column holds what
//! and, once the user has confirmed it, reads each row into a payment or
//! the reasons it can't be one, with [`amount`] reading the amount cells.
//! [`duplicates`] tells which of those payments may be recorded already,
//! and [`file`] what is kept of an uploaded file. [`zip`] reads single
//! files out of the ZIP archive that an OpenDocument file is, and [`ods`]
//! the sheets of LibreOffice Calc files out of it.

pub mod amount;
pub mod duplicates;
pub mod file;
pub mod mapping;
pub mod ods;
pub mod table;
pub mod zip;

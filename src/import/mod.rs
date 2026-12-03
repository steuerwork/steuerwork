//! Getting records in from spreadsheets, CSV files and the clipboard.
//!
//! Every source first becomes the same [`table::Table`] of text cells with
//! their source lines. Reading values out of the cells, checking for
//! duplicates and storing anything happens later, on that one table.

pub mod amount;
pub mod table;

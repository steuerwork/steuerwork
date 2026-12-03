//! Getting records in from spreadsheets, CSV files and the clipboard.
//!
//! Every source first becomes the same [`table::Table`] of text cells with
//! their source lines. [`mapping`] then proposes which column holds what
//! and, once the user has confirmed it, reads each row into a payment or
//! the reasons it can't be one, with [`amount`] reading the amount cells.
//! Checking for duplicates and storing anything happens later.

pub mod amount;
pub mod mapping;
pub mod table;

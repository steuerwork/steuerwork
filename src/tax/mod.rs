//! Tax rules.
//!
//! Every function here is pure: it takes typed facts and the rules of one
//! tax period and returns a typed result with the reasons it rests on. It
//! reads no database, network, clock or model, so the same input always
//! gives the same result.
//!
//! The rules and their legal sources are recorded, with citations and
//! snapshot hashes, in `rules/<year>/`; the constants here name them.

use jiff::civil::Date;

pub mod eur;

/// A legal source that rules rest on, as recorded in `rules/<year>/`.
#[derive(Debug, PartialEq, Eq)]
pub struct Source {
    /// Stable identifier, such as `de.estg.4`.
    pub id: &'static str,
    /// Human-readable title, such as "§ 4 EStG".
    pub title: &'static str,
    pub url: &'static str,
    /// The day the snapshot was taken.
    pub retrieved: Date,
    /// SHA-256 of the paragraph's text in the snapshot, in lowercase hex.
    pub snapshot_sha256: &'static str,
}

/// One rule of one tax period, as recorded in `rules/<year>/`.
#[derive(Debug, PartialEq, Eq)]
pub struct Rule {
    /// Stable identifier, such as `eur.profit`. Never reused for a
    /// different rule.
    pub id: &'static str,
    /// Counts up whenever the rule's logic, inputs or source change.
    pub version: u32,
    /// The exact citation, such as "§ 4 Abs. 3 Satz 1 EStG".
    pub citation: &'static str,
    pub source: &'static Source,
    /// The `article_id` of the help article in `knowledge/de-DE/` that
    /// explains the rule.
    pub article: &'static str,
}

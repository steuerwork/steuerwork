//! The component guide: every component and icon of
//! `docs/ui-components.md` on one page, filled with synthetic values, to
//! check them in both themes, at every width and with assistive
//! technology while working on the UI.
//!
//! Only debug builds have it. It reads no data and writes none, but it is
//! a tool for development, not a page of the application.

use askama::Template;
use axum::http::Uri;
use axum::response::Response;
use jiff::civil::date;

use super::cases::YEAR_FORMAT;
use super::corrections::Shown;
use super::entry_table::AMOUNT_FORMAT;
use super::import::{Opt, SelectField};
use super::{Nav, Shell, Theme, Viewer, render};
use crate::domain::entry::{Description, Entry, EntryKind, PaymentAmount, Reference};
use crate::domain::money::Eur;
use crate::german::format_amount;

/// Where the page is served.
pub(super) const PATH: &str = "/dev/components";

#[derive(Template)]
#[template(path = "components.html")]
struct Components {
    shell: Shell,
    statuses: [StatusExample; 4],
    /// One entry as the value list shows it.
    shown: Shown,
    select: SelectField,
    select_with_error: SelectField,
    /// No error, for fields shown in their normal state.
    no_error: Option<&'static str>,
    /// The error of an invalid year, as the overview shows it.
    year_error: Option<&'static str>,
    /// A table as pasted from a spreadsheet.
    pasted: &'static str,
    /// The message a cell shows for an amount it can't read.
    amount_error: &'static str,
    receipts: String,
    expenses: String,
    profit: String,
    loss: String,
}

/// A status panel or tag in one tone.
struct StatusExample {
    tone: &'static str,
    heading: &'static str,
    tag: &'static str,
    /// The answer a status list shows next to the tag.
    answer: &'static str,
    text: &'static str,
}

const STATUSES: [StatusExample; 4] = [
    StatusExample {
        tone: "success",
        heading: "Im unterstützten Umfang",
        tag: "Passt",
        answer: "Nein",
        text: "Alle Angaben passen zum Umfang dieser Vorschau.",
    },
    StatusExample {
        tone: "warning",
        heading: "Noch offen",
        tag: "Ungeklärt",
        answer: "Weiß nicht",
        text: "3 von 16 Fragen beantwortet. Offene Fragen blockieren den Steuerfall.",
    },
    StatusExample {
        tone: "danger",
        heading: "Nicht unterstützt",
        tag: "Nicht unterstützt",
        answer: "Ja",
        text: "Dieser Sachverhalt wird in dieser Version noch nicht unterstützt.",
    },
    StatusExample {
        tone: "neutral",
        heading: "Storniert",
        tag: "Offen",
        answer: "noch keine",
        text: "Dieser Eintrag zählt nicht mehr mit. Er bleibt mit allen Fassungen sichtbar.",
    },
];

pub(super) async fn show(viewer: Viewer, uri: Uri) -> Response {
    render(&Components {
        shell: Shell::new(Nav::Components, &viewer, &uri),
        statuses: STATUSES,
        shown: Shown::of(&example_entry()),
        select: SelectField {
            id: "example-delimiter",
            label: "Trennzeichen",
            help: Some("Das Zeichen zwischen den Zellen einer Zeile.".to_owned()),
            options: vec![
                Opt::new("tab", "Tabulator", true),
                Opt::new("semicolon", "Semikolon", false),
                Opt::new("comma", "Komma", false),
            ],
            error: None,
        },
        select_with_error: SelectField {
            id: "example-date-column",
            label: "Zahlungsdatum",
            help: Some("Die Spalte mit dem Tag der Zahlung.".to_owned()),
            options: vec![
                Opt::new("", "Bitte wählen", true),
                Opt::new("0", "Spalte 1: Buchungstag", false),
            ],
            error: Some("Die Spalte mit dem Zahlungsdatum auswählen.".to_owned()),
        },
        no_error: None,
        year_error: Some(YEAR_FORMAT),
        pasted: "Buchungstag\tBetrag\tVerwendungszweck\n\
            15.03.2026\t1.200,00\tRE-2026-014 Website Beispiel GmbH\n\
            02.04.2026\t-49,90\tHosting April, Rechnung 2026-04-0001-BEISPIEL-HOSTING-ANBIETER",
        amount_error: AMOUNT_FORMAT,
        receipts: format_amount(Eur::from_cents(3_000_000)),
        expenses: format_amount(Eur::from_cents(600_000)),
        profit: format_amount(Eur::from_cents(2_400_000)),
        loss: format_amount(Eur::from_cents(-123_450)),
    })
}

/// A synthetic receipt; the values are invented.
fn example_entry() -> Entry {
    Entry {
        reference: Reference::parse_optional("RE-2026-014").expect("a valid reference"),
        kind: EntryKind::Receipt,
        paid_on: date(2026, 3, 15),
        amount: PaymentAmount::new(Eur::from_cents(120_000)).expect("a valid amount"),
        description: Some(Description::parse("Website Beispiel GmbH").expect("a valid text")),
    }
}

//! German texts of the eligibility interview.
//!
//! They describe what this version of SteuerWork supports and why it asks.
//! They cite only sources listed in the project's research baseline, and
//! they are not yet reviewed by a tax professional, which the pages say.
//! `{year}` stands for the tax year of the case.

use crate::domain::eligibility::Question;

/// A legal source, linked to its current consolidated text.
pub(super) struct Source {
    pub(super) label: &'static str,
    pub(super) url: &'static str,
}

impl Source {
    /// Who publishes the text, named next to the link.
    pub(super) fn publisher(&self) -> &'static str {
        super::publisher(self.url).unwrap_or("externe Seite")
    }
}

/// Everything shown for one question.
pub(super) struct QuestionText {
    /// The path segment of the question's page.
    pub(super) slug: &'static str,
    /// A short name for lists.
    pub(super) title: &'static str,
    pub(super) question: &'static str,
    /// Clarifies what counts, shown below the question.
    pub(super) hint: Option<&'static str>,
    /// "Warum diese Frage?"
    pub(super) why: &'static str,
    pub(super) sources: &'static [Source],
    /// The help article that explains more, and the section to open it
    /// at: `(article_id, anchor)`.
    pub(super) article: Option<(&'static str, &'static str)>,
}

const ESTG_4: Source = Source {
    label: "§ 4 EStG",
    url: "https://www.gesetze-im-internet.de/estg/__4.html",
};
const ESTG_6: Source = Source {
    label: "§ 6 EStG",
    url: "https://www.gesetze-im-internet.de/estg/__6.html",
};
const ESTG_7: Source = Source {
    label: "§ 7 EStG",
    url: "https://www.gesetze-im-internet.de/estg/__7.html",
};
const ESTG_11: Source = Source {
    label: "§ 11 EStG",
    url: "https://www.gesetze-im-internet.de/estg/__11.html",
};
const USTG_19: Source = Source {
    label: "§ 19 UStG",
    url: "https://www.gesetze-im-internet.de/ustg_1980/__19.html",
};

pub(super) fn text(question: Question) -> QuestionText {
    match question {
        Question::SoleProprietor => QuestionText {
            slug: "sole-proprietor",
            title: "Tätigkeit einer einzelnen Person",
            question: "Wird die Tätigkeit von einer einzelnen Person ausgeübt?",
            hint: Some(
                "Also nicht gemeinsam mit anderen, etwa als GbR oder Partnerschaft, und nicht durch eine Gesellschaft wie eine GmbH oder UG.",
            ),
            why: "Diese Vorschau ist nur für die Einnahmenüberschussrechnung einer einzelnen Person gedacht. Für gemeinsam ausgeübte Tätigkeiten und für Gesellschaften gelten andere Erklärungen und Regeln.",
            sources: &[],
            article: None,
        },
        Question::ResidentAllYear => QuestionText {
            slug: "resident-all-year",
            title: "Wohnsitz in Deutschland",
            question: "Lag der Wohnsitz oder gewöhnliche Aufenthalt im ganzen Jahr {year} in Deutschland?",
            hint: Some(
                "Bei einem Umzug ins Ausland oder aus dem Ausland während des Jahres: Nein wählen.",
            ),
            why: "Ohne Wohnsitz in Deutschland oder bei einem Umzug über die Grenze gelten besondere Regeln, die diese Version nicht abdeckt.",
            sources: &[],
            article: None,
        },
        Question::Freelance => QuestionText {
            slug: "freelance",
            title: "Freiberufliche Tätigkeit",
            question: "Ist die Tätigkeit freiberuflich und kein Gewerbe?",
            hint: Some(
                "Freiberuflich sind zum Beispiel wissenschaftliche, künstlerische, schriftstellerische, unterrichtende oder erzieherische Tätigkeiten. Bei einer Gewerbeanmeldung: Nein wählen. Bei Zweifeln: Weiß nicht wählen und die Frage klären, etwa anhand von Schreiben des Finanzamts oder mit steuerlicher Beratung.",
            ),
            why: "Gewerbliche Tätigkeiten können Gewerbesteuer und weitere Pflichten auslösen. Diese Version deckt nur freiberufliche Tätigkeiten ab.",
            sources: &[],
            article: None,
        },
        Question::SingleActivity => QuestionText {
            slug: "single-activity",
            title: "Einzige selbständige Tätigkeit",
            question: "Ist das die einzige selbständige oder gewerbliche Tätigkeit?",
            hint: Some("Eine Anstellung mit Arbeitslohn zählt hier nicht als weitere Tätigkeit."),
            why: "Mehrere Tätigkeiten brauchen je eine eigene Gewinnermittlung, und für die Kleinunternehmerregelung zählen die Umsätze aller Tätigkeiten zusammen. Diese Version unterstützt genau eine Tätigkeit.",
            sources: &[],
            article: None,
        },
        Question::EstablishedAllYear => QuestionText {
            slug: "established-all-year",
            title: "Tätigkeit im ganzen Jahr",
            question: "Bestand die Tätigkeit schon vor {year} und lief sie das ganze Jahr {year} weiter?",
            hint: Some("Bei einer Gründung oder Aufgabe im Jahr {year}: Nein wählen."),
            why: "Im Jahr der Gründung oder Aufgabe gelten besondere Regeln, zum Beispiel andere Grenzen für die Kleinunternehmerregelung. Diese Version setzt eine bestehende Tätigkeit voraus.",
            sources: &[],
            article: None,
        },
        Question::CashBasisAccounting => QuestionText {
            slug: "cash-basis-accounting",
            title: "Einnahmenüberschussrechnung",
            question: "Wird der Gewinn mit einer Einnahmenüberschussrechnung (EÜR) ermittelt?",
            hint: Some(
                "Also als Überschuss der Betriebseinnahmen über die Betriebsausgaben, ohne Bilanz. Bei Buchführungspflicht oder freiwilliger Bilanzierung: Nein wählen.",
            ),
            why: "SteuerWork bereitet in dieser Version nur die EÜR vor. Bei Bilanzierung ist ein Jahresabschluss nötig, den diese Version nicht erstellt.",
            sources: &[ESTG_4],
            article: Some(("eur-gewinn", "kurz-erklaert")),
        },
        Question::SmallBusinessAllYear => QuestionText {
            slug: "small-business-all-year",
            title: "Kleinunternehmerregelung",
            question: "Galt im ganzen Jahr {year} die Kleinunternehmerregelung, ohne Verzicht darauf?",
            hint: Some(
                "Mit der Kleinunternehmerregelung steht auf Rechnungen keine Umsatzsteuer. Ob sie gilt, hängt unter anderem von den Umsätzen im Vorjahr und im laufenden Jahr ab. SteuerWork prüft das in dieser Version nicht selbst.",
            ),
            why: "Bei regulärer Umsatzsteuer gehören Umsatzsteuer, Vorsteuer und Zahlungen an das Finanzamt in die EÜR und in eigene Erklärungen. Das unterstützt diese Version noch nicht.",
            sources: &[USTG_19],
            article: None,
        },
        Question::VatDespiteSmallBusiness => QuestionText {
            slug: "vat-despite-small-business",
            title: "Umsatzsteuer trotz Kleinunternehmerregelung",
            question: "Gab es im Jahr {year} Vorgänge, für die trotz Kleinunternehmerregelung Umsatzsteuer geschuldet wurde?",
            hint: Some(
                "Zum Beispiel Leistungen von Unternehmen aus dem Ausland, bei denen die Steuerschuld übergeht (Reverse-Charge), Einkäufe aus anderen EU-Staaten oder Rechnungen, auf denen versehentlich Umsatzsteuer stand.",
            ),
            why: "Die Kleinunternehmerregelung befreit nicht von jeder Umsatzsteuer. Solche Fälle brauchen eigene Regeln und Erklärungen, die diese Version nicht abdeckt.",
            sources: &[],
            article: None,
        },
        Question::ForeignTransactions => QuestionText {
            slug: "foreign-transactions",
            title: "Ausland und fremde Währungen",
            question: "Gab es Einnahmen oder Ausgaben mit Geschäftspartnern im Ausland oder in einer anderen Währung als Euro?",
            hint: Some(
                "Auch Software-Abos oder Online-Dienste von Anbietern mit Sitz im Ausland zählen dazu.",
            ),
            why: "Auslandsbezüge können umsatzsteuerliche Pflichten auslösen, und Beträge in fremder Währung müssen umgerechnet werden. Beides unterstützt diese Version nicht.",
            sources: &[],
            article: None,
        },
        Question::NonCashReceipts => QuestionText {
            slug: "non-cash-receipts",
            title: "Einnahmen ohne Geld",
            question: "Gab es Einnahmen, die nicht in Geld bestanden, zum Beispiel Waren, Gutscheine oder Gegenleistungen im Tausch?",
            hint: None,
            why: "Diese Version erfasst nur Einnahmen, die als Geldbetrag gezahlt wurden. Sachwerte müssen bewertet werden, und dafür gibt es noch keine Regeln.",
            sources: &[],
            article: None,
        },
        Question::PassThroughItems => QuestionText {
            slug: "pass-through-items",
            title: "Geld für andere",
            question: "Wurde Geld im Namen und für Rechnung eines anderen eingenommen oder ausgegeben, zum Beispiel Gebühren, die für Kunden ausgelegt und ihnen genau so weiterberechnet wurden?",
            hint: Some(
                "Solche Beträge heißen durchlaufende Posten. Gemeint sind nicht Auslagen, die im eigenen Namen bezahlt und dann in Rechnung gestellt wurden.",
            ),
            why: "Durchlaufende Posten gehören weder zu den Einnahmen noch zu den Ausgaben. Das Trennen solcher Beträge von den übrigen Zahlungen unterstützt diese Version noch nicht.",
            sources: &[ESTG_4],
            article: Some(("eur-gewinn", "wann-nicht")),
        },
        Question::LongLivedAssets => QuestionText {
            slug: "long-lived-assets",
            title: "Gegenstände für mehrere Jahre",
            question: "Wurden im Jahr {year} Gegenstände für die Tätigkeit gekauft oder verkauft, die länger als ein Jahr genutzt werden, oder werden solche Gegenstände noch abgeschrieben?",
            hint: Some(
                "Zum Beispiel Computer, Telefon, Möbel, Kamera oder Fahrzeug, auch wenn sie günstig waren.",
            ),
            why: "Solche Gegenstände werden je nach Preis und Art sofort oder über mehrere Jahre abgesetzt. Diese Regeln sind in dieser Version noch nicht umgesetzt.",
            sources: &[ESTG_6, ESTG_7],
            article: Some(("eur-gewinn", "wann-nicht")),
        },
        Question::MixedUse => QuestionText {
            slug: "mixed-use",
            title: "Private Mitnutzung",
            question: "Gab es Ausgaben für Dinge, die auch privat genutzt werden, zum Beispiel Telefon, Internet oder Auto?",
            hint: None,
            why: "Bei gemischter Nutzung zählt nur der betriebliche Anteil. Diese Aufteilung unterstützt diese Version noch nicht.",
            sources: &[],
            article: Some(("eur-gewinn", "wann-nicht")),
        },
        Question::SpecialExpenses => QuestionText {
            slug: "special-expenses",
            title: "Ausgaben mit besonderen Regeln",
            question: "Gab es Ausgaben für Bewirtung, Geschenke, Reisen, Fahrten oder ein häusliches Arbeitszimmer oder Homeoffice?",
            hint: None,
            why: "Für diese Ausgaben gelten besondere Grenzen und Nachweispflichten. Diese Version kennt sie noch nicht und kann solche Ausgaben deshalb nicht richtig berücksichtigen.",
            sources: &[],
            article: None,
        },
        Question::Loans => QuestionText {
            slug: "loans",
            title: "Darlehen und Kredite",
            question: "Gab es Darlehen oder Kredite, die mit der Tätigkeit zusammenhängen?",
            hint: Some("Zum Beispiel für Anschaffungen oder zur Überbrückung."),
            why: "Ein Darlehen selbst ist weder Einnahme noch Ausgabe, die Zinsen können dagegen Betriebsausgaben sein. Diese Unterscheidung unterstützt diese Version noch nicht.",
            sources: &[],
            article: None,
        },
        Question::YearBoundaryPayments => QuestionText {
            slug: "year-boundary-payments",
            title: "Zahlungen um den Jahreswechsel",
            question: "Gab es regelmäßig wiederkehrende Einnahmen oder Ausgaben, etwa Miete oder Beiträge, die kurz vor oder nach einem Jahreswechsel fällig waren oder bezahlt wurden?",
            hint: Some(
                "Gemeint sind beide Jahreswechsel: zu Beginn und am Ende des Jahres {year}.",
            ),
            why: "Normalerweise zählt eine Zahlung in dem Jahr, in dem sie geflossen ist. Für regelmäßig wiederkehrende Zahlungen kurz um den Jahreswechsel gibt es eine Ausnahme, die diese Version noch nicht umsetzt.",
            sources: &[ESTG_11],
            article: Some(("eur-gewinn", "wann-nicht")),
        },
    }
}

/// The question whose page has this path segment.
pub(super) fn question_for_slug(slug: &str) -> Option<Question> {
    Question::ALL
        .into_iter()
        .find(|&question| text(question).slug == slug)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_are_unique_and_url_safe() {
        let mut slugs: Vec<_> = Question::ALL.iter().map(|&q| text(q).slug).collect();
        for slug in &slugs {
            assert!(
                slug.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
                "{slug}"
            );
        }
        slugs.sort_unstable();
        slugs.dedup();
        assert_eq!(slugs.len(), Question::ALL.len());
        for question in Question::ALL {
            assert_eq!(question_for_slug(text(question).slug), Some(question));
        }
    }

    #[test]
    fn texts_use_no_formal_address() {
        for question in Question::ALL {
            let text = text(question);
            for part in [text.title, text.question, text.why]
                .into_iter()
                .chain(text.hint)
            {
                for word in part.split(|c: char| !c.is_alphabetic()) {
                    assert!(
                        !["Sie", "Ihr", "Ihre", "Ihnen", "wir", "Wir"].contains(&word),
                        "{question:?}: {part}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_source_has_a_known_publisher() {
        for question in Question::ALL {
            for source in text(question).sources {
                assert!(
                    super::super::publisher(source.url).is_some(),
                    "{}",
                    source.url
                );
            }
        }
    }

    #[test]
    fn questions_are_questions() {
        for question in Question::ALL {
            assert!(text(question).question.ends_with('?'), "{question:?}");
        }
    }
}

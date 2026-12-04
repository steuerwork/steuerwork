//! Receipts and expenses through the web interface.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::PgPool;
use steuerwork::domain::case::CaseLabel;
use steuerwork::domain::entry::{Description, Entry, EntryKind, PaymentAmount};
use steuerwork::domain::money::Eur;
use steuerwork::domain::period::TaxYear;
use steuerwork::persistence::{self, cases, entries};
use tower::ServiceExt;

struct Reply {
    status: StatusCode,
    location: Option<String>,
    body: String,
}

async fn send(pool: &PgPool, request: Request<Body>) -> Reply {
    let response = common::app(pool.clone(), 8080)
        .await
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let location = response
        .headers()
        .get(header::LOCATION)
        .map(|value| value.to_str().unwrap().to_owned());
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    Reply {
        status,
        location,
        body: String::from_utf8(bytes.to_vec()).unwrap(),
    }
}

async fn get(pool: &PgPool, path: &str) -> Reply {
    let request = Request::get(path)
        .header(header::HOST, "localhost:8080")
        .body(Body::empty())
        .unwrap();
    send(pool, request).await
}

async fn post(pool: &PgPool, path: &str, form: &str) -> Reply {
    let request = Request::post(path)
        .header(header::HOST, "localhost:8080")
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(form.to_owned()))
        .unwrap();
    send(pool, request).await
}

/// Creates a case and returns the path of its receipts and expenses.
async fn new_case(pool: &PgPool, year: i32) -> String {
    let tenant = persistence::single_tenant(pool).await.unwrap();
    let label = CaseLabel::parse("Beispielfall").unwrap();
    let id = cases::create(pool, tenant, &label, TaxYear::new(year).unwrap())
        .await
        .unwrap();
    format!("/cases/{id}/entries")
}

/// The entry ids of the empty rows of the table for new payments.
fn row_ids(body: &str) -> Vec<String> {
    let marker = r#"name="entry" value=""#;
    body.match_indices(marker)
        .map(|(start, _)| body[start + marker.len()..start + marker.len() + 36].to_owned())
        .collect()
}

/// The ids of the rows for new payments, which have no version.
fn new_row_ids(body: &str) -> Vec<String> {
    let marker = r#"name="entry" value=""#;
    body.match_indices(marker)
        .filter_map(|(start, _)| {
            let id = &body[start + marker.len()..start + marker.len() + 36];
            let rest = &body[start + marker.len() + 36..];
            let version = &rest[rest.find(r#"name="version" value=""#)? + 22..];
            version.starts_with('"').then(|| id.to_owned())
        })
        .collect()
}

/// The entry id of the first row for a new payment.
async fn new_form_id(pool: &PgPool, list: &str) -> String {
    let reply = get(pool, list).await;
    assert_eq!(reply.status, StatusCode::OK);
    new_row_ids(&reply.body).remove(0)
}

/// Where the table leads after storing.
fn stored(list: &str, new: usize, corrected: usize, cancelled: usize) -> Option<String> {
    Some(format!(
        "{list}?saved={new}&corrected={corrected}&cancelled={cancelled}"
    ))
}

fn form(id: &str, kind: &str, date: &str, amount: &str, description: &str) -> String {
    let encode = |text: &str| {
        text.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect::<String>()
    };
    format!(
        "entry={id}&kind={kind}&date={}&amount={}&description={}",
        encode(date),
        encode(amount),
        encode(description)
    )
}

/// One row of the table for new payments, as the browser sends it.
fn row(id: &str, reference: &str, date: &str, amount: &str, description: &str) -> String {
    form(id, "", date, amount, description).replacen(
        "kind=&",
        &format!("version=&reference={}&", encode(reference)),
        1,
    )
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Adds an entry through a table of one row and checks it was stored.
async fn add(pool: &PgPool, list: &str, kind: &str, date: &str, amount: &str, description: &str) {
    let id = new_form_id(pool, list).await;
    let signed = if kind == "expense" {
        format!("-{amount}")
    } else {
        amount.to_owned()
    };
    let reply = post(pool, list, &row(&id, "", date, &signed, description)).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    assert_eq!(reply.location, stored(list, 1, 0, 0));
}

#[sqlx::test]
async fn a_new_case_has_no_entries(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    let reply = get(&pool, &list).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.body.contains("<h1>Einnahmen und Ausgaben</h1>"));
    assert!(reply.body.contains("Noch keine Zahlung gespeichert."));
    assert!(reply.body.contains("0,00\u{a0}€</span> aus 0 Einträgen"));
    assert!(
        reply
            .body
            .contains(r#"<h2 id="payments-title">Zahlungen</h2>"#)
    );
    assert!(reply.body.contains(&format!(
        r#"<a href="{list}" aria-current="page">Einnahmen und Ausgaben</a>"#
    )));
    assert!(reply.body.contains("Steuerinterview noch offen"));
}

#[sqlx::test]
async fn the_table_starts_with_empty_rows_and_explains_its_columns(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    let reply = get(&pool, &list).await;
    assert_eq!(reply.status, StatusCode::OK);
    let body = &reply.body;
    let ids = row_ids(body);
    assert_eq!(ids.len(), 5);
    assert!(!body.contains(r#"name="kind""#), "the sign gives the kind");
    assert!(body.contains(r#"aria-label="Beleg-Nr., Zeile 1""#));
    assert!(body.contains("bezahltes mit\n          Minus davor, zum Beispiel -49,90"));
    assert!(body.contains(r#"<input type="text" id="amount-5" name="amount" size="1" aria-label="Betrag in Euro, Zeile 5" value="" autocomplete="off" inputmode="decimal""#));
    // Each control is named by its column and row and described by the
    // column's explanation.
    assert!(body.contains(r#"<span class="cell-label" aria-hidden="true">Zahlungsdatum</span>"#));
    assert!(body.contains(r#"aria-label="Zahlungsdatum, Zeile 3""#));
    assert!(body.contains(r#"aria-describedby="help-date""#));
    assert!(body.contains(r#"<dd id="help-date">"#));
    assert!(body.contains("im Jahr 2026"));
    assert!(body.contains("„15.3.“ und „15.3.26“ werden zu\n          15.03.2026 ergänzt"));
    assert!(body.contains(&format!(
        "höchstens\n          {} Zeichen. Nötig, wenn keine Beleg-Nr. angegeben ist.",
        Description::MAX_CHARS
    )));
    // Each visit hands out fresh ids.
    assert_ne!(ids, row_ids(&get(&pool, &list).await.body));
}

#[sqlx::test]
async fn filled_rows_are_stored_together_and_empty_ones_left_out(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    let ids = row_ids(&get(&pool, &list).await.body);
    let table = [
        row(&ids[0], "RE-1", "15.03.2026", "1.200", "Honorar"),
        row(&ids[1], "", "", "", ""),
        row(&ids[2], "", "2026-02-01", "-49,9", "Software"),
    ]
    .join("&");
    let reply = post(&pool, &list, &table).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    assert_eq!(reply.location, stored(&list, 2, 0, 0));
    let page = get(&pool, reply.location.as_deref().unwrap()).await.body;
    assert!(page.contains("2 neue Zahlungen gespeichert"));
    // A successful save is announced, and focus stays where it lands.
    assert!(page.contains(r#"<section class="status-panel status-success" role="status""#));
    assert!(!page.contains("autofocus"));
    assert!(page.contains("1.200,00\u{a0}€</span> aus 1 Eintrag"));
    assert!(page.contains("49,90\u{a0}€</span> aus 1 Eintrag"));
    assert!(
        page.contains(r#"value="RE-1""#),
        "saved rows are rows of the grid"
    );
    assert!(!get(&pool, &list).await.body.contains("gespeichert</h2>"));
}

#[sqlx::test]
async fn one_wrong_row_keeps_the_whole_table(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    let ids = row_ids(&get(&pool, &list).await.body);
    let table = [
        row(&ids[0], "", "15.03.2026", "100", "Honorar"),
        row(&ids[1], "", "1.2.2025", "-12,505", "Porto"),
    ]
    .join("&");
    let reply = post(&pool, &list, &table).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let body = &reply.body;
    assert!(body.contains("<title>Fehler: Einnahmen und Ausgaben"));
    assert!(body.contains("Nichts gespeichert"));
    assert!(body.contains(
        r##"<a href="#date-2">Zeile 2, Zahlungsdatum: Ein Zahlungsdatum im Jahr 2026 eingeben."##
    ));
    assert!(
        body.contains(r##"<a href="#amount-2">Zeile 2, Betrag: Betrag wie 1.234,50 eingeben"##)
    );
    // Every value stays, readable ones in their usual form.
    assert!(body.contains(r#"value="100,00""#));
    assert!(body.contains(r#"value="01.02.2025""#));
    assert!(body.contains(r#"value="-12,505""#));
    assert!(body.contains(&format!(r#"name="entry" value="{}""#, ids[1])));
    assert!(body.contains(r#"aria-describedby="help-amount amount-2-error" aria-invalid="true""#));
    // The sign alone tells the kind; no label repeats it.
    assert!(!body.contains("cell-kind"));
    assert!(
        get(&pool, &list)
            .await
            .body
            .contains("Noch keine Zahlung gespeichert.")
    );
}

#[sqlx::test]
async fn short_dates_are_completed_and_stored_in_one_step(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    let ids = new_row_ids(&get(&pool, &list).await.body);
    let table = [
        row(&ids[0], "", "15.3.", "100", "Honorar"),
        row(&ids[1], "", "1.1.26", "-5", "Porto"),
    ]
    .join("&");
    let reply = post(&pool, &list, &table).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    let body = get(&pool, &list).await.body;
    assert!(body.contains(r#"value="15.03.2026""#));
    assert!(body.contains(r#"value="01.01.2026""#));
}

#[sqlx::test]
async fn more_rows_keep_what_was_typed(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    let ids = row_ids(&get(&pool, &list).await.body);
    let table = format!("{}&action=more", row(&ids[0], "", "1.2.", "-12,5", "Porto"));
    let reply = post(&pool, &list, &table).await;
    assert_eq!(reply.status, StatusCode::OK);
    let body = &reply.body;
    assert_eq!(row_ids(body).len(), 6);
    assert!(body.contains(r#"value="1.2.""#), "nothing is checked yet");
    assert!(!body.contains("error-summary"));
    assert!(
        get(&pool, &list)
            .await
            .body
            .contains("Noch keine Zahlung gespeichert.")
    );
}

#[sqlx::test]
async fn a_table_without_filled_rows_is_explained(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    let id = new_form_id(&pool, &list).await;
    let reply = post(&pool, &list, &row(&id, " ", "", "", "")).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        reply
            .body
            .contains(r##"<a href="#payments-title">Nichts zu speichern"##)
    );
}

#[sqlx::test]
async fn a_table_coming_back_with_unstored_input_says_so(pool: PgPool) {
    const UNSAVED: &str = "novalidate data-unsaved>";
    let list = new_case(&pool, 2026).await;
    let page = get(&pool, &list).await.body;
    assert!(page.contains("novalidate>"));
    assert!(!page.contains(UNSAVED));
    let ids = row_ids(&page);

    let more = |table: String| format!("{table}&action=more");
    let typed = row(&ids[0], "", "1.2.", "-12,5", "Porto");
    let empty = row(&ids[0], "", "", "", "");
    assert!(
        post(&pool, &list, &more(typed.clone()))
            .await
            .body
            .contains(UNSAVED)
    );
    assert!(
        !post(&pool, &list, &more(empty.clone()))
            .await
            .body
            .contains(UNSAVED)
    );
    let wrong = row(&ids[0], "", "1.2.2025", "-12,5", "Porto");
    assert!(post(&pool, &list, &wrong).await.body.contains(UNSAVED));
    // Nothing to store is nothing to lose.
    assert!(!post(&pool, &list, &empty).await.body.contains(UNSAVED));
}

#[sqlx::test]
async fn two_entries_are_listed_with_their_totals(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    add(
        &pool,
        &list,
        "receipt",
        "15.03.2026",
        "30.000",
        "Honorar Projekt A",
    )
    .await;
    add(
        &pool,
        &list,
        "expense",
        "1.2.2026",
        "6.000,00 €",
        "Software-Abonnement",
    )
    .await;

    let reply = get(&pool, &list).await;
    assert_eq!(reply.status, StatusCode::OK);
    let body = &reply.body;
    let expense = body.find("Software-Abonnement").unwrap();
    let receipt = body.find("Honorar Projekt A").unwrap();
    assert!(expense < receipt, "listed by payment date");
    assert!(body.contains(r#"value="01.02.2026""#));
    assert!(body.contains(r#"value="15.03.2026""#));
    assert!(body.contains("30.000,00\u{a0}€</span> aus 1 Eintrag"));
    assert!(body.contains("6.000,00\u{a0}€</span> aus 1 Eintrag"));
    assert!(!body.contains("Noch keine Zahlung gespeichert."));
}

#[sqlx::test]
async fn sending_the_same_form_twice_stores_one_entry(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    let id = new_form_id(&pool, &list).await;
    let sent = row(&id, "", "15.03.2026", "100", "Honorar");
    for _ in 0..2 {
        let reply = post(&pool, &list, &sent).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER);
    }
    let body = get(&pool, &list).await.body;
    assert_eq!(body.matches(r#"value="Honorar""#).count(), 1);
    assert!(body.contains("100,00\u{a0}€</span> aus 1 Eintrag"));

    // The same table changed and sent again is refused, not stored twice.
    let changed = row(&id, "", "15.03.2026", "200", "Honorar");
    let reply = post(&pool, &list, &changed).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(
        reply
            .body
            .contains("schon einmal gespeichert, mit anderen Angaben")
    );
    assert!(reply.body.contains(r#"value="200,00""#));
    let body = get(&pool, &list).await.body;
    assert!(body.contains("100,00\u{a0}€</span> aus 1 Eintrag"));
}

#[sqlx::test]
async fn invalid_input_is_shown_again_with_every_error(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    let id = new_form_id(&pool, &list).await;
    let reply = post(
        &pool,
        &list,
        &format!("entry={id}&version=&reference=&date=31.04.2026&amount=12,505&description=+Rest+"),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let body = &reply.body;
    assert!(body.contains("<title>Fehler: Einnahmen und Ausgaben"));
    assert!(body.contains("Nichts gespeichert"));
    assert!(body.contains(
        r##"<a href="#date-1">Zeile 1, Zahlungsdatum: Diesen Tag gibt es im Kalender nicht. Zahlungsdatum prüfen.</a>"##
    ));
    assert!(
        body.contains(r##"<a href="#amount-1">Zeile 1, Betrag: Betrag wie 1.234,50 eingeben"##)
    );
    // Below the row, each message with the id its control refers to.
    // Each message sits in its cell, referenced by the control.
    assert!(body.contains(r#"<td class="cell cell-invalid">"#));
    assert!(body.contains(r#"<span class="cell-error" id="date-1-error">Diesen Tag gibt es"#));
    assert!(!body.contains(r#"id="description-1-error""#));
    // What was entered stays, and the same id keeps the form idempotent.
    assert!(body.contains(r#"value="31.04.2026""#));
    assert!(body.contains(r#"value="12,505""#));
    assert!(body.contains(r#"value=" Rest ""#));
    assert!(body.contains(&format!(r#"name="entry" value="{id}""#)));
    assert_eq!(body.matches(r#"aria-invalid="true""#).count(), 2);

    let body = get(&pool, &list).await.body;
    assert!(body.contains("Noch keine Zahlung gespeichert."));
}

#[sqlx::test]
async fn payments_from_another_year_are_refused(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    for date in ["31.12.2025", "01.01.2027"] {
        let id = new_form_id(&pool, &list).await;
        let reply = post(&pool, &list, &row(&id, "", date, "-10", "Miete")).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{date}");
        assert!(
            reply
                .body
                .contains("Ein Zahlungsdatum im Jahr 2026 eingeben.")
        );
    }
}

#[sqlx::test]
async fn zero_and_ambiguous_amounts_are_refused(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    for (amount, message) in [
        ("0", "Ein Betrag von 0,00 € ist keine Zahlung."),
        ("--5", "mit Minus davor für eine Ausgabe"),
        ("1,234", "mit Minus davor für eine Ausgabe"),
        ("12 50", "mit Minus davor für eine Ausgabe"),
        ("-1000000000", "höchstens 999.999.999,99 €"),
    ] {
        let id = new_form_id(&pool, &list).await;
        let reply = post(&pool, &list, &row(&id, "", "02.01.2026", amount, "x")).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{amount}");
        assert!(reply.body.contains(message), "{amount}");
    }
}

#[sqlx::test]
async fn a_malformed_entry_id_is_a_bad_request(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    for id in ["", "123", "0195F0A0-0000-7000-8000-000000000000"] {
        let reply = post(&pool, &list, &row(id, "", "02.01.2026", "-1", "x")).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{id:?}");
    }
}

#[sqlx::test]
async fn unknown_and_foreign_cases_are_not_found(pool: PgPool) {
    // The app serves the only tenant there is when it starts.
    let app = common::app(pool.clone(), 8080).await;
    let other = persistence::create_tenant(&pool, "Anderer Haushalt")
        .await
        .unwrap();
    let label = CaseLabel::parse("Fremder Fall").unwrap();
    let foreign = cases::create(&pool, other, &label, TaxYear::new(2026).unwrap())
        .await
        .unwrap();
    let id = entries::new_id(&pool).await.unwrap();
    let entry = Entry {
        reference: None,
        kind: EntryKind::Receipt,
        paid_on: jiff::civil::Date::constant(2026, 3, 15),
        amount: PaymentAmount::new(Eur::from_cents(100)).unwrap(),
        description: Some(Description::parse("Fremde Zahlung").unwrap()),
    };
    entries::create(&pool, other, foreign, id, &entry)
        .await
        .unwrap();

    for list in [
        format!("/cases/{foreign}/entries"),
        "/cases/0195f0a0-0000-7000-8000-000000000000/entries".to_owned(),
        "/cases/unknown-case/entries".to_owned(),
    ] {
        let new_id = entries::new_id(&pool).await.unwrap();
        for request in [
            Request::get(&list).body(Body::empty()),
            Request::post(&list)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .header("sec-fetch-site", "same-origin")
                .body(Body::from(row(
                    &new_id.to_string(),
                    "",
                    "02.01.2026",
                    "-1",
                    "x",
                ))),
        ] {
            let mut request = request.unwrap();
            request
                .headers_mut()
                .insert(header::HOST, "localhost:8080".parse().unwrap());
            let reply = app.clone().oneshot(request).await.unwrap();
            assert_eq!(reply.status(), StatusCode::NOT_FOUND, "{list}");
            let body = reply.into_body().collect().await.unwrap().to_bytes();
            assert!(!String::from_utf8_lossy(&body).contains("Fremde"));
        }
    }
    assert_eq!(entries::list(&pool, other, foreign).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn a_case_without_year_takes_no_entries(pool: PgPool) {
    let id: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO tax_case (tenant_id, label) SELECT id, 'Ohne Jahr' FROM tenant RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let list = format!("/cases/{id}/entries");
    let reply = get(&pool, &list).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.body.contains("kein Steuerjahr gespeichert"));
    assert!(!reply.body.contains("Neue Zahlungen"));
    assert!(!reply.body.contains(r#"name="entry""#));
    let id = entries::new_id(&pool).await.unwrap().to_string();
    let reply = post(&pool, &list, &row(&id, "", "02.01.2026", "-1", "x")).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(reply.location.as_deref(), Some(list.as_str()));
}

#[sqlx::test]
async fn a_fitting_case_shows_no_warning_and_leads_here(pool: PgPool) {
    use steuerwork::domain::eligibility::Question;
    use steuerwork::domain::fact::Fact;
    use steuerwork::persistence::eligibility::{self, Answer};

    let list = new_case(&pool, 2026).await;
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = cases::list(&pool, tenant).await.unwrap()[0].id;
    for question in Question::ALL {
        let answer = if question.supported_answer() {
            Answer::Yes
        } else {
            Answer::No
        };
        eligibility::save(&pool, tenant, case, question, Fact::Missing, answer)
            .await
            .unwrap();
    }

    let reply = get(&pool, &list).await;
    assert!(!reply.body.contains("Steuerinterview noch offen"));
    assert!(!reply.body.contains("Nicht unterstützt"));
    let interview = get(&pool, &format!("/cases/{case}/interview")).await;
    assert!(interview.body.contains("Im unterstützten Umfang"));
    assert!(interview.body.contains(&format!(
        r#"<a href="{list}">Einnahmen und Ausgaben</a> erfassen"#
    )));
}

/// The path of the only entry on the list.
async fn only_entry(pool: &PgPool, list: &str) -> String {
    let body = get(pool, list).await.body;
    let marker = format!(r#"<a class="icon-link" href="{list}/"#);
    let mut links = body.match_indices(&marker).map(|(start, _)| {
        let path = &body[start + marker.len() - list.len() - 1..];
        path[..path.find('"').unwrap()].to_owned()
    });
    let path = links.find(|path| !path.ends_with("/new")).unwrap();
    assert!(
        links.all(|path| path.ends_with("/new")),
        "more than one entry"
    );
    path
}

/// The rows of the history table, in order.
fn history_rows(body: &str) -> Vec<String> {
    let table = &body[body.find(r#"<table class="history">"#).unwrap()..];
    let table = &table[..table.find("</table>").unwrap()];
    table
        .split("<tr")
        .skip(2)
        .map(|row| {
            row.split("<td")
                .skip(1)
                .map(|cell| {
                    let text = &cell[cell.find('>').unwrap() + 1..];
                    text[..text.find("</td>").unwrap()].to_owned()
                })
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .collect()
}

fn correction(version: i32, kind: &str, date: &str, amount: &str, description: &str) -> String {
    form("x", kind, date, amount, description).replacen("entry=x", &format!("version={version}"), 1)
}

#[sqlx::test]
async fn a_correction_is_visible_and_counted_once(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    add(
        &pool,
        &list,
        "receipt",
        "15.03.2026",
        "30.000",
        "Honorar Projekt A",
    )
    .await;
    let entry = only_entry(&pool, &list).await;

    let page = get(&pool, &entry).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains("<h1>Einnahme: Honorar Projekt A</h1>"));
    // A sub-page leads one level up, at the top.
    assert!(page.body.contains(&format!(
        r#"<a class="back-link" href="{list}">Zurück zu Einnahmen und Ausgaben</a>"#
    )));
    assert!(
        page.body
            .contains(r#"<caption class="visually-hidden">Fassungen dieses Eintrags</caption>"#)
    );
    assert!(
        page.body
            .contains(&format!(r#"href="{entry}/correct">Korrigieren</a>"#))
    );
    assert_eq!(
        history_rows(&page.body),
        ["1 (aktuell) | Erfasst |  | Einnahme | 15.03.2026 | 30.000,00\u{a0}€ | Honorar Projekt A"]
    );

    // The form starts with the stored values, based on version 1.
    let form_page = get(&pool, &format!("{entry}/correct")).await;
    assert_eq!(form_page.status, StatusCode::OK);
    assert!(form_page.body.contains(&format!(
        r#"<a class="back-link" href="{entry}">Zurück zum Eintrag</a>"#
    )));
    for value in [
        r#"value="receipt" checked"#,
        r#"value="15.03.2026""#,
        r#"value="30.000,00""#,
        r#"value="Honorar Projekt A""#,
        r#"name="version" value="1""#,
    ] {
        assert!(form_page.body.contains(value), "{value}");
    }

    let reply = post(
        &pool,
        &format!("{entry}/correct"),
        &format!(
            "{}&reference=+RE-2026-014+",
            correction(1, "receipt", "16.03.2026", "29.000,00", "Honorar Projekt A")
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    assert_eq!(reply.location.as_deref(), Some(entry.as_str()));

    let page = get(&pool, &entry).await;
    assert_eq!(
        history_rows(&page.body),
        [
            "1 | Erfasst |  | Einnahme | 15.03.2026 | 30.000,00\u{a0}€ | Honorar Projekt A",
            "2 (aktuell) | Korrigiert | RE-2026-014 | Einnahme | 16.03.2026 | 29.000,00\u{a0}€ | Honorar Projekt A",
        ]
    );
    assert!(page.body.contains("<dt>Beleg-Nr.</dt><dd>RE-2026-014</dd>"));
    let body = get(&pool, &list).await.body;
    assert!(body.contains(r#"value="RE-2026-014""#));
    assert_eq!(body.matches(r#"value="Honorar Projekt A""#).count(), 1);
    assert!(body.contains(r#"name="version" value="2""#));
    assert!(body.contains("29.000,00\u{a0}€</span> aus 1 Eintrag"));
    assert!(!body.contains("30.000,00"));
}

#[sqlx::test]
async fn an_unchanged_correction_adds_no_version(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    add(&pool, &list, "expense", "02.01.2026", "49,90", "Fachbuch").await;
    let entry = only_entry(&pool, &list).await;
    let reply = post(
        &pool,
        &format!("{entry}/correct"),
        &correction(1, "expense", "2.1.2026", "49,9", " Fachbuch "),
    )
    .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(history_rows(&get(&pool, &entry).await.body).len(), 1);
}

#[sqlx::test]
async fn a_correction_based_on_an_old_version_is_shown_first(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    add(&pool, &list, "expense", "02.01.2026", "100", "Miete").await;
    let entry = only_entry(&pool, &list).await;
    let path = format!("{entry}/correct");
    let first_tab = correction(1, "expense", "02.01.2026", "110", "Miete");
    let second_tab = correction(1, "expense", "02.01.2026", "120", "Miete Januar");
    assert_eq!(
        post(&pool, &path, &first_tab).await.status,
        StatusCode::SEE_OTHER
    );

    let reply = post(&pool, &path, &second_tab).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    let body = &reply.body;
    assert!(body.contains("<title>Fehler: Eintrag korrigieren"));
    assert!(body.contains("inzwischen an anderer Stelle korrigiert"));
    assert!(body.contains("110,00\u{a0}€"), "the stored amount is named");
    assert!(body.contains(r#"value="120""#), "the entered values stay");
    assert!(body.contains(r#"value="Miete Januar""#));
    assert!(body.contains(r#"name="version" value="2""#));
    assert_eq!(history_rows(&get(&pool, &entry).await.body).len(), 2);

    // Sending it again, now based on version 2, is a deliberate choice.
    let again = correction(2, "expense", "02.01.2026", "120", "Miete Januar");
    assert_eq!(
        post(&pool, &path, &again).await.status,
        StatusCode::SEE_OTHER
    );
    let rows = history_rows(&get(&pool, &entry).await.body);
    assert_eq!(rows.len(), 3);
    assert!(rows[2].contains("120,00"));
}

#[sqlx::test]
async fn an_invalid_correction_is_explained(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    add(&pool, &list, "expense", "02.01.2026", "100", "Miete").await;
    let entry = only_entry(&pool, &list).await;
    let reply = post(
        &pool,
        &format!("{entry}/correct"),
        &correction(1, "expense", "02.01.2027", "", "Miete"),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.body.contains("Korrektur nicht gespeichert"));
    assert!(
        reply
            .body
            .contains("Ein Zahlungsdatum im Jahr 2026 eingeben.")
    );
    assert!(reply.body.contains("Betrag eingeben, zum Beispiel 125,50."));
    assert!(reply.body.contains(r#"value="02.01.2027""#));
    assert_eq!(history_rows(&get(&pool, &entry).await.body).len(), 1);

    let form =
        correction(1, "expense", "02.01.2026", "1", "x").replacen("version=1", "version=eins", 1);
    let reply = post(&pool, &format!("{entry}/correct"), &form).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
}

#[sqlx::test]
async fn a_cancelled_entry_stays_visible_and_stops_counting(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    add(&pool, &list, "receipt", "15.03.2026", "500", "Vortrag").await;
    let entry = only_entry(&pool, &list).await;
    let path = format!("{entry}/cancel");

    let confirm = get(&pool, &path).await;
    assert_eq!(confirm.status, StatusCode::OK);
    assert!(confirm.body.contains("<h1>Eintrag stornieren?</h1>"));
    assert!(confirm.body.contains(&format!(
        r#"<a class="back-link" href="{entry}">Zurück zum Eintrag</a>"#
    )));
    assert!(confirm.body.contains("500,00\u{a0}€"));
    assert!(confirm.body.contains(r#"name="version" value="1""#));

    let reply = post(&pool, &path, "version=1").await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(reply.location.as_deref(), Some(entry.as_str()));

    let page = get(&pool, &entry).await.body;
    assert!(page.contains("Storniert</h2>"));
    assert!(!page.contains(">Korrigieren</a>"));
    assert_eq!(
        history_rows(&page),
        [
            "1 | Erfasst |  | Einnahme | 15.03.2026 | 500,00\u{a0}€ | Vortrag",
            "2 (aktuell) | Storniert |  | Einnahme | 15.03.2026 | 500,00\u{a0}€ | Vortrag",
        ]
    );
    let body = get(&pool, &list).await.body;
    assert!(body.contains("row-cancelled"));
    assert!(body.contains(r#"<td class="cell cell-storno">storniert</td>"#));
    assert!(body.contains("0,00\u{a0}€</span> aus 0 Einträgen"));

    // Neither correcting nor cancelling again changes anything.
    for (path, form) in [
        (
            format!("{entry}/correct"),
            correction(2, "receipt", "15.03.2026", "1", "x"),
        ),
        (format!("{entry}/cancel"), "version=2".to_owned()),
    ] {
        let reply = get(&pool, &path).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER, "{path}");
        let reply = post(&pool, &path, &form).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER, "{path}");
    }
    assert_eq!(history_rows(&get(&pool, &entry).await.body).len(), 2);
}

#[sqlx::test]
async fn a_cancellation_based_on_an_old_version_is_confirmed_again(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    add(&pool, &list, "expense", "02.01.2026", "100", "Miete").await;
    let entry = only_entry(&pool, &list).await;
    let corrected = correction(1, "expense", "02.01.2026", "110", "Miete");
    post(&pool, &format!("{entry}/correct"), &corrected).await;

    let reply = post(&pool, &format!("{entry}/cancel"), "version=1").await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.body.contains("Nicht storniert"));
    assert!(reply.body.contains("110,00\u{a0}€"));
    assert!(reply.body.contains(r#"name="version" value="2""#));
    assert!(!get(&pool, &entry).await.body.contains("Storniert</h2>"));
}

#[sqlx::test]
async fn entries_of_other_cases_are_not_found(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    add(&pool, &list, "expense", "02.01.2026", "100", "Miete").await;
    let entry = only_entry(&pool, &list).await;
    let id = entry.rsplit('/').next().unwrap();
    let other_list = new_case(&pool, 2026).await;

    for path in [
        format!("{other_list}/{id}"),
        format!("{list}/0195f0a0-0000-7000-8000-000000000000"),
        format!("{list}/unknown-entry"),
        format!("{list}/{}", id.to_uppercase()),
    ] {
        for suffix in ["", "/correct", "/cancel"] {
            let reply = get(&pool, &format!("{path}{suffix}")).await;
            assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}{suffix}");
        }
        let reply = post(&pool, &format!("{path}/cancel"), "version=1").await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
        let form = correction(1, "expense", "02.01.2026", "1", "x");
        let reply = post(&pool, &format!("{path}/correct"), &form).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
    }
    assert_eq!(history_rows(&get(&pool, &entry).await.body).len(), 1);
}

#[sqlx::test]
async fn a_too_long_reference_is_explained(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    add(&pool, &list, "expense", "02.01.2026", "49,90", "Fachbuch").await;
    let entry = only_entry(&pool, &list).await;
    let reply = post(
        &pool,
        &format!("{entry}/correct"),
        &format!(
            "{}&reference={}",
            correction(1, "expense", "02.01.2026", "49,90", "Fachbuch"),
            "x".repeat(51)
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        reply
            .body
            .contains(r##"<a href="#reference">Beleg-Nr. auf höchstens 50 Zeichen kürzen.</a>"##)
    );
    assert!(
        reply
            .body
            .contains(r#"aria-describedby="reference-help reference-error" aria-invalid="true""#)
    );
}

#[sqlx::test]
async fn a_beleg_nr_may_stand_in_for_the_description(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    let ids = row_ids(&get(&pool, &list).await.body);
    let table = [
        row(&ids[0], "RE-2026-014", "15.03.2026", "1.200", ""),
        row(&ids[1], "", "16.03.2026", "-20", " "),
    ]
    .join("&");
    let reply = post(&pool, &list, &table).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.body.contains(
        r##"<a href="#description-2">Zeile 2, Beschreibung: Beschreibung oder Beleg-Nr. eingeben, damit sich die Zahlung zuordnen lässt.</a>"##
    ));
    assert!(!reply.body.contains(r#"id="description-1-error""#));

    let table = [
        row(&ids[0], "RE-2026-014", "15.03.2026", "1.200", ""),
        row(&ids[1], "RE-2026-015", "16.03.2026", "-20", " "),
    ]
    .join("&");
    let reply = post(&pool, &list, &table).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    let body = get(&pool, &list).await.body;
    assert!(body.contains(r#"value="RE-2026-014""#));
    let entry = format!("{list}/{}", ids[0]);
    let page = get(&pool, &entry).await.body;
    assert!(page.contains("<h1>Einnahme: Beleg RE-2026-014</h1>"));
    assert!(page.contains("<dt>Beschreibung</dt><dd>keine</dd>"));
}

#[sqlx::test]
async fn column_widths_come_from_their_cookie_or_the_default(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    let with_cookie = |cookie: &'static str| {
        Request::get(&list)
            .header(header::HOST, "localhost:8080")
            .header(header::COOKIE, cookie)
            .body(Body::empty())
            .unwrap()
    };
    let widths = |body: &str| -> Vec<String> {
        body.match_indices(r#"<col width=""#)
            .map(|(start, _)| {
                let value = &body[start + r#"<col width=""#.len()..];
                value[..value.find('"').unwrap()].to_owned()
            })
            .collect()
    };
    let default = get(&pool, &list).await.body;
    assert_eq!(widths(&default), ["72", "136", "160", "136", "104"]);
    assert!(default.contains("<col>"), "Beschreibung takes the rest");
    assert!(!default.contains("is-wide"));

    let set = send(
        &pool,
        with_cookie("theme=dark; entry-column-widths=200.96.150"),
    )
    .await;
    assert_eq!(widths(&set.body), ["72", "200", "96", "150", "104"]);

    let wide = send(&pool, with_cookie("entry-column-widths=136.120.136.2400")).await;
    assert_eq!(
        widths(&wide.body),
        ["72", "136", "120", "136", "2400", "104"]
    );
    assert!(wide.body.contains(r#"class="sheet-scroll is-wide""#));

    // An earlier version's cookie held shares of the table; read as
    // pixels it would make the table wider than the content.
    let legacy = send(&pool, with_cookie("entry-columns=180.160.160.440")).await;
    assert_eq!(widths(&legacy.body), widths(&default));
    assert!(!legacy.body.contains("is-wide"));

    // Widths out of bounds are ignored.
    let broken = send(&pool, with_cookie("entry-column-widths=20.20.20")).await;
    assert_eq!(widths(&broken.body), widths(&default));
}

/// The rows of the grid on `body` as a browser sends them: entry,
/// version, Beleg-Nr., date, amount and description, in order.
fn grid_rows(body: &str) -> Vec<[String; 6]> {
    let value_after = |from: usize, name: &str| -> (String, usize) {
        let at = from + body[from..].find(&format!(r#"name="{name}""#)).unwrap();
        let start = at + body[at..].find(r#"value=""#).unwrap() + r#"value=""#.len();
        let end = start + body[start..].find('"').unwrap();
        (body[start..end].to_owned(), end)
    };
    let mut rows = Vec::new();
    let mut position = 0;
    while let Some(found) = body[position..].find(r#"name="entry""#) {
        let mut at = position + found;
        let mut row: [String; 6] = Default::default();
        for (slot, name) in row.iter_mut().zip([
            "entry",
            "version",
            "reference",
            "date",
            "amount",
            "description",
        ]) {
            let (value, end) = value_after(at, name);
            *slot = value;
            at = end;
        }
        rows.push(row);
        position = at;
    }
    rows
}

/// The grid as a form body, with `change` applied to its rows and the
/// Storno boxes of the rows numbered in `cancel` ticked.
fn grid_form(rows: &[[String; 6]], cancel: &[usize]) -> String {
    let mut fields: Vec<String> = Vec::new();
    for row in rows {
        for (name, value) in [
            "entry",
            "version",
            "reference",
            "date",
            "amount",
            "description",
        ]
        .iter()
        .zip(row)
        {
            fields.push(format!("{name}={}", encode(value)));
        }
    }
    for &number in cancel {
        fields.push(format!("cancel={}", rows[number - 1][0]));
    }
    fields.join("&")
}

#[sqlx::test]
async fn saved_rows_are_corrected_and_cancelled_in_the_grid(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    add(&pool, &list, "receipt", "15.03.2026", "1.000", "Honorar").await;
    add(&pool, &list, "expense", "01.02.2026", "49,90", "Software").await;

    let page = get(&pool, &list).await.body;
    let mut rows = grid_rows(&page);
    // Saved first, by payment date, each with its version and a link to
    // its history; then the empty rows.
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[0][1], "1");
    assert_eq!(rows[0][4], "-49,90");
    assert_eq!(rows[1][5], "Honorar");
    assert_eq!(rows[2][1], "");
    assert!(page.contains(&format!(
        r#"<span class="sheet-row-prefix">Zeile </span>1</span><a class="icon-link" href="{list}/{}">"#,
        rows[0][0]
    )));
    assert!(page.contains(r#"aria-label="Stornieren, Zeile 1""#));
    assert!(
        !page.contains(r#"aria-label="Stornieren, Zeile 3""#),
        "new rows have no Storno box"
    );

    rows[1][4] = "1.100".to_owned();
    let reply = post(&pool, &list, &grid_form(&rows, &[1])).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    assert_eq!(reply.location, stored(&list, 0, 1, 1));
    let page = get(&pool, reply.location.as_deref().unwrap()).await.body;
    assert!(page.contains("1 Korrektur und 1 Stornierung gespeichert"));
    assert!(page.contains("1.100,00\u{a0}€</span> aus 1 Eintrag"));
    assert!(page.contains("0,00\u{a0}€</span> aus 0 Einträgen"));
    assert!(page.contains("row-cancelled"));
    let rows_after = grid_rows(&page);
    assert_eq!(rows_after[1][1], "2");

    // The same grid sent again stores nothing more.
    let again = post(&pool, &list, &grid_form(&rows, &[1])).await;
    assert_eq!(again.status, StatusCode::SEE_OTHER, "{}", again.body);
    let body = get(&pool, &list).await.body;
    assert!(body.contains(r#"name="version" value="2""#));
    assert!(!body.contains(r#"name="version" value="3""#));
}

#[sqlx::test]
async fn a_row_changed_and_ticked_for_storno_is_refused(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    add(&pool, &list, "expense", "01.02.2026", "49,90", "Software").await;
    let mut rows = grid_rows(&get(&pool, &list).await.body);
    rows[0][4] = "-59,90".to_owned();
    let reply = post(&pool, &list, &grid_form(&rows, &[1])).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.body.contains(r##"<a href="#reference-1">Zeile 1: Entweder die Angaben ändern oder die Zahlung stornieren"##));
}

#[sqlx::test]
async fn a_row_changed_elsewhere_is_not_overwritten(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    add(&pool, &list, "expense", "01.02.2026", "49,90", "Software").await;
    let mut rows = grid_rows(&get(&pool, &list).await.body);
    // Another tab corrects it meanwhile.
    let entry = format!("{list}/{}", rows[0][0]);
    let corrected = post(
        &pool,
        &format!("{entry}/correct"),
        &correction(1, "expense", "01.02.2026", "39,90", "Software"),
    )
    .await;
    assert_eq!(corrected.status, StatusCode::SEE_OTHER);

    rows[0][4] = "-59,90".to_owned();
    let reply = post(&pool, &list, &grid_form(&rows, &[])).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.body.contains("inzwischen an anderer Stelle geändert"));
    assert!(
        reply
            .body
            .contains("Eingegeben war: 01.02.2026 | -59,90 | Software.")
    );
    let shown = grid_rows(&reply.body);
    assert_eq!(shown[0][4], "-39,90");
    assert_eq!(shown[0][1], "2");
    let body = get(&pool, &list).await.body;
    assert!(body.contains(r#"value="-39,90""#));
}

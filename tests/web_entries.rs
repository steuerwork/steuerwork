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

/// The entry id handed out with the form for a new entry.
async fn new_form_id(pool: &PgPool, list: &str) -> String {
    let reply = get(pool, &format!("{list}/new")).await;
    assert_eq!(reply.status, StatusCode::OK);
    let marker = r#"name="entry" value=""#;
    let start = reply.body.find(marker).unwrap() + marker.len();
    reply.body[start..start + 36].to_owned()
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

/// Adds an entry through the form and checks it was stored.
async fn add(pool: &PgPool, list: &str, kind: &str, date: &str, amount: &str, description: &str) {
    let id = new_form_id(pool, list).await;
    let reply = post(pool, list, &form(&id, kind, date, amount, description)).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    assert_eq!(reply.location.as_deref(), Some(list));
}

#[sqlx::test]
async fn a_new_case_has_no_entries(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    let reply = get(&pool, &list).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.body.contains("<h1>Einnahmen und Ausgaben</h1>"));
    assert!(
        reply
            .body
            .contains("Noch keine Einnahmen oder Ausgaben erfasst.")
    );
    assert!(reply.body.contains("0,00\u{a0}€</span> aus 0 Einträgen"));
    assert!(reply.body.contains(&format!(r#"href="{list}/new""#)));
    assert!(reply.body.contains(&format!(
        r#"<a href="{list}" aria-current="page">Einnahmen und Ausgaben</a>"#
    )));
    assert!(reply.body.contains("Steuerinterview noch offen"));
}

#[sqlx::test]
async fn the_new_entry_form_starts_empty(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    let reply = get(&pool, &format!("{list}/new")).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(!reply.body.contains(r#"value="receipt" checked"#));
    assert!(!reply.body.contains(r#"value="expense" checked"#));
    assert!(reply.body.contains(r#"inputmode="decimal""#));
    assert!(reply.body.contains("im Jahr 2026"));
    // Each visit hands out a fresh id.
    assert_ne!(
        new_form_id(&pool, &list).await,
        new_form_id(&pool, &list).await
    );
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
    assert!(body.contains("<td>01.02.2026</td>"));
    assert!(body.contains("<td>15.03.2026</td>"));
    assert!(body.contains("30.000,00\u{a0}€</span> aus 1 Eintrag"));
    assert!(body.contains("6.000,00\u{a0}€</span> aus 1 Eintrag"));
    assert!(!body.contains("Noch keine Einnahmen"));
}

#[sqlx::test]
async fn sending_the_same_form_twice_stores_one_entry(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    let id = new_form_id(&pool, &list).await;
    let sent = form(&id, "receipt", "15.03.2026", "100", "Honorar");
    for _ in 0..2 {
        let reply = post(&pool, &list, &sent).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER);
    }
    let body = get(&pool, &list).await.body;
    assert_eq!(body.matches("<td>Honorar</td>").count(), 1);
    assert!(body.contains("100,00\u{a0}€</span> aus 1 Eintrag"));

    // The same form changed and sent again is refused, not stored twice.
    let changed = form(&id, "receipt", "15.03.2026", "200", "Honorar");
    let reply = post(&pool, &list, &changed).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.body.contains("Bereits gespeichert"));
    assert!(reply.body.contains(r#"value="200""#));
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
        &format!("entry={id}&date=31.04.2026&amount=12.50&description=+Rest+"),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let body = &reply.body;
    assert!(body.contains("<title>Fehler: Eintrag hinzufügen"));
    assert!(body.contains("Eintrag nicht gespeichert"));
    assert!(body.contains(r##"<a href="#kind-receipt">Einnahme oder Ausgabe auswählen.</a>"##));
    assert!(body.contains("Diesen Tag gibt es im Kalender nicht."));
    assert!(body.contains("Cent mit einem Komma abtrennen, zum Beispiel 12,50."));
    assert!(!body.contains(r#"id="description-error""#));
    // What was entered stays, and the same id keeps the form idempotent.
    assert!(body.contains(r#"value="31.04.2026""#));
    assert!(body.contains(r#"value="12.50""#));
    assert!(body.contains(r#"value=" Rest ""#));
    assert!(body.contains(&format!(r#"name="entry" value="{id}""#)));
    assert_eq!(body.matches(r#"aria-invalid="true""#).count(), 2);

    let body = get(&pool, &list).await.body;
    assert!(body.contains("Noch keine Einnahmen oder Ausgaben erfasst."));
}

#[sqlx::test]
async fn payments_from_another_year_are_refused(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    for date in ["31.12.2025", "01.01.2027"] {
        let id = new_form_id(&pool, &list).await;
        let reply = post(&pool, &list, &form(&id, "expense", date, "10", "Miete")).await;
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
        ("0", "Einen Betrag über 0,00 € eingeben."),
        ("-5", "ohne Vorzeichen"),
        ("1.23", "Cent mit einem Komma abtrennen"),
        ("1000000000", "höchstens 999.999.999,99 €"),
    ] {
        let id = new_form_id(&pool, &list).await;
        let reply = post(
            &pool,
            &list,
            &form(&id, "expense", "02.01.2026", amount, "x"),
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{amount}");
        assert!(reply.body.contains(message), "{amount}");
    }
}

#[sqlx::test]
async fn a_malformed_entry_id_is_a_bad_request(pool: PgPool) {
    let list = new_case(&pool, 2026).await;
    for id in ["", "123", "0195F0A0-0000-7000-8000-000000000000"] {
        let reply = post(&pool, &list, &form(id, "expense", "02.01.2026", "1", "x")).await;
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
        kind: EntryKind::Receipt,
        paid_on: jiff::civil::Date::constant(2026, 3, 15),
        amount: PaymentAmount::new(Eur::from_cents(100)).unwrap(),
        description: Description::parse("Fremde Zahlung").unwrap(),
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
            Request::get(format!("{list}/new")).body(Body::empty()),
            Request::post(&list)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .header("sec-fetch-site", "same-origin")
                .body(Body::from(form(
                    &new_id.to_string(),
                    "expense",
                    "02.01.2026",
                    "1",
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
    assert!(!reply.body.contains("Eintrag hinzufügen"));
    let reply = get(&pool, &format!("{list}/new")).await;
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

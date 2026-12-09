//! The CSV file of a case's payments through the web interface: what it
//! holds, how it is sent, and where it is offered.
//!
//! Expected cells are written by hand from the entries each test stores.

mod common;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use jiff::civil::Date;
use sqlx::PgPool;
use steuerwork::domain::case::CaseLabel;
use steuerwork::domain::entry::{Description, Entry, EntryKind, PaymentAmount};
use steuerwork::domain::money::Eur;
use steuerwork::domain::period::TaxYear;
use steuerwork::persistence::cases::CaseId;
use steuerwork::persistence::{self, TenantId, cases, entries};
use tower::ServiceExt;

async fn send(app: axum::Router, path: &str) -> (StatusCode, HeaderMap, String) {
    let request = Request::get(path)
        .header(header::HOST, "localhost:8080")
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

async fn get(pool: &PgPool, path: &str) -> (StatusCode, HeaderMap, String) {
    send(common::app(pool.clone(), 8080).await, path).await
}

async fn new_case(pool: &PgPool) -> (TenantId, CaseId) {
    let tenant = persistence::single_tenant(pool).await.unwrap();
    let label = CaseLabel::parse("Beispielfall").unwrap();
    let case = cases::create(pool, tenant, &label, TaxYear::new(2026).unwrap())
        .await
        .unwrap();
    (tenant, case)
}

async fn add(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
    kind: EntryKind,
    paid_on: Date,
    cents: i64,
    description: &str,
) -> (entries::EntryId, Entry) {
    let entry = Entry {
        reference: None,
        kind,
        paid_on,
        amount: PaymentAmount::new(Eur::from_cents(cents)).unwrap(),
        description: Some(Description::parse(description).unwrap()),
    };
    let id = entries::new_id(pool).await.unwrap();
    entries::create(pool, tenant, case, id, &entry)
        .await
        .unwrap();
    (id, entry)
}

fn file(case: CaseId) -> String {
    format!("/cases/{case}/payments.csv")
}

#[sqlx::test]
async fn the_file_holds_every_counted_payment_by_date(pool: PgPool) {
    let (tenant, case) = new_case(&pool).await;
    let date = |month, day| Date::new(2026, month, day).unwrap();
    add(
        &pool,
        tenant,
        case,
        EntryKind::Receipt,
        date(9, 15),
        1_200_000,
        "Honorar September",
    )
    .await;
    add(
        &pool,
        tenant,
        case,
        EntryKind::Expense,
        date(5, 2),
        99_999,
        "Laptop",
    )
    .await;
    let (id, porto) = add(
        &pool,
        tenant,
        case,
        EntryKind::Expense,
        date(4, 1),
        490,
        "Porto",
    )
    .await;
    entries::cancel(&pool, tenant, case, id, 1, &porto)
        .await
        .unwrap();

    let (status, headers, body) = get(&pool, &file(case)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "text/csv; charset=utf-8");
    let disposition = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
    let name = disposition
        .strip_prefix("attachment; filename=\"zahlungen-2026-")
        .and_then(|rest| rest.strip_suffix(".csv\""))
        .unwrap_or_else(|| panic!("{disposition}"));
    assert!(
        name.len() == 8 && name.bytes().all(|b| b.is_ascii_hexdigit()),
        "{name}"
    );
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        body,
        "\u{FEFF}Zahlungsdatum;Einnahme/Ausgabe;Beschreibung;Beleg-Nr.;Betrag\r\n\
         02.05.2026;Ausgabe;Laptop;;-999,99\r\n\
         15.09.2026;Einnahme;Honorar September;;12000,00\r\n"
    );

    // The summary offers it, with the same code in its name.
    let (_, _, summary) = get(&pool, &format!("/cases/{case}/summary")).await;
    assert!(summary.contains(&format!(
        r#"<a href="/cases/{case}/payments.csv" download>Zahlungen als Tabelle herunterladen (CSV)</a>"#
    )));
    let shown = summary
        .split_once(r#"<span class="data-code">"#)
        .unwrap()
        .1
        .split_once("</span>")
        .unwrap()
        .0
        .replace(' ', "");
    assert_eq!(shown, name);
}

#[sqlx::test]
async fn a_case_without_payments_has_only_the_header_and_no_link(pool: PgPool) {
    let (_, case) = new_case(&pool).await;
    let (status, _, body) = get(&pool, &file(case)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        "\u{FEFF}Zahlungsdatum;Einnahme/Ausgabe;Beschreibung;Beleg-Nr.;Betrag\r\n"
    );
    let (_, _, summary) = get(&pool, &format!("/cases/{case}/summary")).await;
    assert!(!summary.contains("payments.csv"));
}

#[sqlx::test]
async fn unknown_and_foreign_cases_are_not_found(pool: PgPool) {
    let app = common::app(pool.clone(), 8080).await;
    let other = persistence::create_tenant(&pool, "Anderer Haushalt")
        .await
        .unwrap();
    let foreign = cases::create(
        &pool,
        other,
        &CaseLabel::parse("Fremder Fall").unwrap(),
        TaxYear::new(2026).unwrap(),
    )
    .await
    .unwrap();
    add(
        &pool,
        other,
        foreign,
        EntryKind::Receipt,
        Date::new(2026, 1, 2).unwrap(),
        100,
        "Fremde Zahlung",
    )
    .await;
    for path in [
        file(foreign),
        "/cases/00000000-0000-0000-0000-000000000000/payments.csv".to_owned(),
        "/cases/unknown-case/payments.csv".to_owned(),
    ] {
        let (status, _, body) = send(app.clone(), &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(!body.contains("Fremde Zahlung"));
    }
}

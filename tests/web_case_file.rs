//! The JSON file of a whole case through the web interface: what it
//! holds, how it is sent, and where it is offered.
//!
//! Expected values are written by hand from the entries each test stores.

mod common;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use jiff::civil::Date;
use serde_json::{Value, json};
use sqlx::PgPool;
use steuerwork::domain::case::CaseLabel;
use steuerwork::domain::eligibility::Question;
use steuerwork::domain::entry::{Description, Entry, EntryKind, PaymentAmount};
use steuerwork::domain::fact::Fact;
use steuerwork::domain::money::Eur;
use steuerwork::domain::period::TaxYear;
use steuerwork::persistence::cases::CaseId;
use steuerwork::persistence::eligibility::{self, Answer};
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

fn entry(kind: EntryKind, paid_on: Date, cents: i64, description: &str) -> Entry {
    Entry {
        reference: None,
        kind,
        paid_on,
        amount: PaymentAmount::new(Eur::from_cents(cents)).unwrap(),
        description: Some(Description::parse(description).unwrap()),
    }
}

async fn add(pool: &PgPool, tenant: TenantId, case: CaseId, entry: &Entry) -> entries::EntryId {
    let id = entries::new_id(pool).await.unwrap();
    entries::create(pool, tenant, case, id, entry)
        .await
        .unwrap();
    id
}

fn file(case: CaseId) -> String {
    format!("/cases/{case}/case.json")
}

#[sqlx::test]
async fn the_file_holds_the_case_its_history_and_the_result(pool: PgPool) {
    let (tenant, case) = new_case(&pool).await;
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
    let date = |month, day| Date::new(2026, month, day).unwrap();
    let honorar = entry(EntryKind::Receipt, date(9, 15), 1_000_000, "Honorar");
    let id = add(&pool, tenant, case, &honorar).await;
    let corrected = entry(EntryKind::Receipt, date(9, 15), 1_200_000, "Honorar");
    entries::correct(&pool, tenant, case, id, 1, &corrected)
        .await
        .unwrap();
    add(
        &pool,
        tenant,
        case,
        &entry(EntryKind::Expense, date(5, 2), 99_999, "Laptop"),
    )
    .await;
    let porto = entry(EntryKind::Expense, date(4, 1), 490, "Porto");
    let porto_id = add(&pool, tenant, case, &porto).await;
    entries::cancel(&pool, tenant, case, porto_id, 1, &porto)
        .await
        .unwrap();

    let (status, headers, body) = get(&pool, &file(case)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/json");
    let disposition = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
    let name = disposition
        .strip_prefix("attachment; filename=\"steuerfall-2026-")
        .and_then(|rest| rest.strip_suffix(".json\""))
        .unwrap_or_else(|| panic!("{disposition}"));
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");

    let value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["format"], "steuerwork-case");
    assert_eq!(value["format_version"], 1);
    assert_eq!(value["data_code"], name);
    assert_eq!(
        value["case"],
        json!({"id": case.to_string(), "label": "Beispielfall", "tax_year": 2026})
    );
    assert_eq!(value["interview"].as_array().unwrap().len(), 16);
    assert_eq!(value["interview"][0]["answer"], "yes");

    // By payment date: Porto (cancelled), Laptop, Honorar (corrected).
    let entries = value["entries"].as_array().unwrap();
    let versions = |index: usize| {
        entries[index]["versions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|version| {
                (
                    version["version"].as_i64().unwrap(),
                    version["amount"].as_str().unwrap().to_owned(),
                    version["cancelled"].as_bool().unwrap(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0]["id"], porto_id.to_string());
    assert_eq!(
        versions(0),
        [(1, "4.90".to_owned(), false), (2, "4.90".to_owned(), true)]
    );
    assert_eq!(versions(1), [(1, "999.99".to_owned(), false)]);
    assert_eq!(entries[2]["id"], id.to_string());
    assert_eq!(
        versions(2),
        [
            (1, "10000.00".to_owned(), false),
            (2, "12000.00".to_owned(), false)
        ]
    );
    let recorded_at = entries[2]["versions"][1]["recorded_at"].as_str().unwrap();
    assert!(
        recorded_at.parse::<jiff::Timestamp>().is_ok() && recorded_at.ends_with('Z'),
        "{recorded_at}"
    );

    // 12,000.00 − 999.99 = 11,000.01; the cancelled Porto doesn't count.
    let result = &value["result"];
    assert_eq!(result["status"], "calculated");
    assert_eq!(
        result["receipts"],
        json!({"amount": "12000.00", "count": 1})
    );
    assert_eq!(result["expenses"], json!({"amount": "999.99", "count": 1}));
    assert_eq!(result["profit"], "11000.01");
    assert_eq!(result["steps"][2]["rule"]["id"], "eur.profit");

    // The summary offers it, with the same code in its name.
    let (_, _, summary) = get(&pool, &format!("/cases/{case}/summary")).await;
    assert!(summary.contains(&format!(
        r#"<a href="/cases/{case}/case.json" download>Ganzen Steuerfall als Datei speichern (JSON)</a>"#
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
async fn a_new_case_has_a_file_with_the_reasons_and_the_link(pool: PgPool) {
    let (_, case) = new_case(&pool).await;
    let (status, _, body) = get(&pool, &file(case)).await;
    assert_eq!(status, StatusCode::OK);
    let value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["entries"], json!([]));
    assert_eq!(value["interview"][0]["answer"], "unanswered");
    assert_eq!(value["result"]["status"], "blocked");
    assert_eq!(
        value["result"]["reasons"][0],
        json!({"reason": "unanswered", "question": "sole_proprietor"})
    );
    let (_, _, summary) = get(&pool, &format!("/cases/{case}/summary")).await;
    assert!(summary.contains(&file(case)));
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
        &entry(
            EntryKind::Receipt,
            Date::new(2026, 1, 2).unwrap(),
            100,
            "Fremde Zahlung",
        ),
    )
    .await;
    for path in [
        file(foreign),
        "/cases/00000000-0000-0000-0000-000000000000/case.json".to_owned(),
        "/cases/unknown-case/case.json".to_owned(),
    ] {
        let (status, _, body) = send(app.clone(), &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(!body.contains("Fremde Zahlung"));
        assert!(!body.contains("Fremder Fall"));
    }
}

//! The summary of a case through the web interface: what it shows in
//! each state, and its code that changes with the data.
//!
//! Expected amounts are worked out by hand from the entries each test
//! stores, never by running the calculation.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use jiff::civil::Date;
use sqlx::PgPool;
use steuerwork::domain::case::CaseLabel;
use steuerwork::domain::eligibility::Question;
use steuerwork::domain::entry::{Description, Entry, EntryKind, PaymentAmount};
use steuerwork::domain::fact::Fact;
use steuerwork::domain::money::Eur;
use steuerwork::domain::period::TaxYear;
use steuerwork::persistence::cases::CaseId;
use steuerwork::persistence::eligibility::{self, Answer};
use steuerwork::persistence::entries::EntryId;
use steuerwork::persistence::{self, TenantId, cases, entries};
use tower::ServiceExt;

async fn get(pool: &PgPool, path: &str) -> (StatusCode, String) {
    send(common::app(pool.clone(), 8080).await, path).await
}

async fn send(app: axum::Router, path: &str) -> (StatusCode, String) {
    let request = Request::get(path)
        .header(header::HOST, "localhost:8080")
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

async fn new_case(pool: &PgPool, year: i32) -> (TenantId, CaseId) {
    let tenant = persistence::single_tenant(pool).await.unwrap();
    let label = CaseLabel::parse("Beispielfall").unwrap();
    let case = cases::create(pool, tenant, &label, TaxYear::new(year).unwrap())
        .await
        .unwrap();
    (tenant, case)
}

/// Answers every question with the answer that fits the scope, except
/// those given in `except`, which get the given answer or none.
async fn answer_all(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
    except: &[(Question, Option<Answer>)],
) {
    for question in Question::ALL {
        let answer = match except.iter().find(|(q, _)| *q == question) {
            Some((_, answer)) => *answer,
            None if question.supported_answer() => Some(Answer::Yes),
            None => Some(Answer::No),
        };
        if let Some(answer) = answer {
            eligibility::save(pool, tenant, case, question, Fact::Missing, answer)
                .await
                .unwrap();
        }
    }
}

async fn add(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
    kind: EntryKind,
    paid_on: Date,
    cents: i64,
    description: &str,
) -> (EntryId, Entry) {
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

fn page(case: CaseId) -> String {
    format!("/cases/{case}/summary")
}

/// The data code shown on the page.
fn code(body: &str) -> &str {
    body.split_once(r#"<span class="data-code">"#)
        .unwrap()
        .1
        .split_once("</span>")
        .unwrap()
        .0
}

/// The section of the page from the heading with `id` to the next card.
fn section<'a>(body: &'a str, id: &str) -> &'a str {
    let start = body.split_once(&format!(r#"<h2 id="{id}">"#)).unwrap().1;
    start.split_once("</section>").unwrap().0
}

#[sqlx::test]
async fn a_calculated_case_shows_result_payments_and_sources(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(&pool, tenant, case, &[]).await;
    let date = |month, day| Date::new(2026, month, day).unwrap();
    add(
        &pool,
        tenant,
        case,
        EntryKind::Receipt,
        date(3, 15),
        1_800_000,
        "Honorar März",
    )
    .await;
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
        600_000,
        "Laptop",
    )
    .await;
    let (status, body) = get(&pool, &page(case)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<h1>Zusammenfassung</h1>"));
    assert!(body.contains("Beispielfall"));
    assert!(body.contains(&format!("SteuerWork {}", steuerwork::VERSION)));
    assert!(body.contains(&format!(
        r#"<a class="back-link" href="/cases/{case}">Zurück zur Übersicht</a>"#
    )));
    let code = code(&body);
    assert_eq!(code.len(), 9, "{code}");
    // No form lines: their mapping isn't officially verified.
    assert!(body.contains("nennt keine Zeilen der Anlage EÜR"));

    // 18,000 + 12,000 = 30,000; 30,000 − 6,000 = 24,000.
    let result = section(&body, "result-title");
    assert!(result.contains("30.000,00\u{a0}€"));
    assert!(result.contains("6.000,00\u{a0}€"));
    assert!(result.contains("24.000,00\u{a0}€"));
    assert!(body.contains(r#"<h2 id="months-title">"#));

    let receipts = section(&body, "receipts-list");
    assert!(receipts.contains("(2 Zahlungen)"));
    assert!(receipts.contains("15.03.2026"));
    assert!(receipts.contains("Honorar September"));
    assert!(receipts.contains("30.000,00\u{a0}€"));
    assert!(!receipts.contains("Laptop"));
    assert!(!receipts.contains("der erfassten Einträge"));
    let expenses = section(&body, "expenses-list");
    assert!(expenses.contains("(1 Zahlung)"));
    assert!(expenses.contains("Laptop"));

    let answers = section(&body, "answers-title");
    assert_eq!(answers.matches("Passt").count(), Question::ALL.len());

    let trace = section(&body, "trace-title");
    assert!(trace.contains(">https://www.gesetze-im-internet.de/estg/__11.html</a>"));
    assert!(trace.contains("<code>eur.profit</code>"));
    for rules in steuerwork::tax::eur::Rules::all() {
        assert!(trace.contains(rules.profit.source.snapshot_sha256));
    }
}

#[sqlx::test]
async fn a_blocked_case_shows_why_and_what_is_recorded(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    let date = Date::new(2026, 2, 1).unwrap();
    add(
        &pool,
        tenant,
        case,
        EntryKind::Receipt,
        date,
        10_000,
        "Honorar",
    )
    .await;
    let (status, body) = get(&pool, &page(case)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Noch kein Gewinn ermittelt"));
    assert!(body.contains("16 Fragen im Steuerinterview sind noch nicht beantwortet."));
    assert!(!body.contains(r#"<h2 id="result-title">"#));
    assert!(!body.contains(r#"<h2 id="trace-title">"#));
    let receipts = section(&body, "receipts-list");
    assert!(receipts.contains("Summe der erfassten Einträge"));
    assert!(receipts.contains("100,00\u{a0}€"));
    assert!(section(&body, "expenses-list").contains("Keine Ausgaben erfasst."));
    assert!(section(&body, "answers-title").contains("Noch nicht beantwortet"));
}

#[sqlx::test]
async fn an_unsupported_case_says_so(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(
        &pool,
        tenant,
        case,
        &[(Question::MixedUse, Some(Answer::Yes))],
    )
    .await;
    let (_, body) = get(&pool, &page(case)).await;
    assert!(body.contains("Kein Gewinn ermittelt: nicht unterstützt"));
    assert!(section(&body, "answers-title").contains("Nicht unterstützt"));
}

#[sqlx::test]
async fn the_code_changes_with_every_saved_change_only(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(&pool, tenant, case, &[]).await;
    let date = Date::new(2026, 4, 1).unwrap();
    let (id, entry) = add(
        &pool,
        tenant,
        case,
        EntryKind::Expense,
        date,
        4_990,
        "Porto",
    )
    .await;
    let first = code(&get(&pool, &page(case)).await.1).to_owned();
    // Showing the page again changes nothing.
    assert_eq!(code(&get(&pool, &page(case)).await.1), first);

    // A correction is a new version.
    let corrected = Entry {
        amount: PaymentAmount::new(Eur::from_cents(5_990)).unwrap(),
        ..entry.clone()
    };
    entries::correct(&pool, tenant, case, id, 1, &corrected)
        .await
        .unwrap();
    let second = code(&get(&pool, &page(case)).await.1).to_owned();
    assert_ne!(second, first);

    // So is a cancellation; the cancelled entry is left out and counted.
    entries::cancel(&pool, tenant, case, id, 2, &corrected)
        .await
        .unwrap();
    let (_, body) = get(&pool, &page(case)).await;
    assert_ne!(code(&body), second);
    assert!(body.contains("1 stornierter Eintrag ist nicht aufgeführt"));
    assert!(!section(&body, "expenses-list").contains("Porto"));

    // So is an answer.
    let before = code(&body).to_owned();
    eligibility::save(
        &pool,
        tenant,
        case,
        Question::MixedUse,
        Fact::Known(false),
        Answer::Unknown,
    )
    .await
    .unwrap();
    assert_ne!(code(&get(&pool, &page(case)).await.1), before);
}

#[sqlx::test]
async fn the_overview_and_the_calculation_link_to_it(pool: PgPool) {
    let (_, case) = new_case(&pool, 2026).await;
    let link = format!(r#"<a href="/cases/{case}/summary">Zusammenfassung zum Ausdrucken</a>"#);
    for path in [
        format!("/cases/{case}"),
        format!("/cases/{case}/calculation"),
    ] {
        assert!(get(&pool, &path).await.1.contains(&link), "{path}");
    }
}

#[sqlx::test]
async fn unknown_cases_are_not_found(pool: PgPool) {
    for path in [
        "/cases/not-a-case/summary".to_owned(),
        format!("/cases/{}/summary", "0190a000-0000-7000-8000-000000000000"),
    ] {
        assert_eq!(get(&pool, &path).await.0, StatusCode::NOT_FOUND, "{path}");
    }
}

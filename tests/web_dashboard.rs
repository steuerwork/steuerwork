//! The overview of one case through the web interface: the next step,
//! the steps and the figures.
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
) {
    let entry = Entry {
        reference: None,
        kind,
        paid_on,
        amount: PaymentAmount::new(Eur::from_cents(cents)).unwrap(),
        description: Some(Description::parse("Beispiel").unwrap()),
    };
    let id = entries::new_id(pool).await.unwrap();
    entries::create(pool, tenant, case, id, &entry)
        .await
        .unwrap();
}

fn page(case: CaseId) -> String {
    format!("/cases/{case}")
}

/// The next step's link: its address and label.
fn next_step(body: &str) -> (&str, &str) {
    let card = body
        .split_once(r#"<h2 id="next-title">Nächster Schritt</h2>"#)
        .expect("a next step")
        .1;
    let link = card.split_once(r#"<a class="button" href=""#).unwrap().1;
    let (url, rest) = link.split_once(r#"">"#).unwrap();
    (url, rest.split_once("</a>").unwrap().0)
}

#[sqlx::test]
async fn a_new_case_starts_with_the_interview(pool: PgPool) {
    let (_, case) = new_case(&pool, 2026).await;
    let (status, body) = get(&pool, &page(case)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<h1>Übersicht</h1>"));
    // „Übersicht“ in the navigation is this case's overview.
    assert!(body.contains(&format!(
        r#"<a href="/cases/{case}" aria-current="page">Übersicht</a>"#
    )));
    assert!(body.contains(r#"<a href="/">Alle Steuerfälle</a>"#));
    let (url, label) = next_step(&body);
    assert!(
        url.starts_with(&format!("/cases/{case}/interview/")),
        "{url}"
    );
    assert_eq!(label, "Steuerinterview beginnen");
    assert!(body.contains("0 von 16 Fragen beantwortet"));
    assert!(body.contains("0 von 3 Schritten erledigt"));
    assert!(body.contains(r#"max="3" value="0""#));
    // Nothing recorded: zero sums are what was recorded, the profit unknown.
    assert!(body.contains("Nicht ermittelt"));
    assert!(body.contains("erfasst, aus 0 Einnahmen"));
    assert!(!body.contains("je Monat ansehen"));
    // The fourth step is shown but not offered.
    assert!(body.contains("An das Finanzamt übermitteln"));
    assert!(body.contains("Noch nicht verfügbar"));
    assert!(body.contains(&format!("/knowledge/eur-gewinn?back=%2Fcases%2F{case}")));
}

#[sqlx::test]
async fn an_open_question_comes_next(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    let last = Question::ALL[Question::ALL.len() - 1];
    answer_all(&pool, tenant, case, &[(last, None)]).await;
    let (_, body) = get(&pool, &page(case)).await;
    let (url, label) = next_step(&body);
    assert!(url.starts_with(&format!("/cases/{case}/interview/")));
    assert_eq!(label, "Nächste Frage beantworten");
    assert!(body.contains("15 von 16 Fragen beantwortet"));
    assert!(body.contains(r#"max="16" value="15""#));
}

#[sqlx::test]
async fn an_unclear_answer_comes_next(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(
        &pool,
        tenant,
        case,
        &[(Question::ALL[0], Some(Answer::Unknown))],
    )
    .await;
    let (_, body) = get(&pool, &page(case)).await;
    assert_eq!(next_step(&body).1, "Ungeklärte Frage beantworten");
    assert!(body.contains("Prüfen"));
}

#[sqlx::test]
async fn after_the_interview_payments_come_next(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(&pool, tenant, case, &[]).await;
    let (_, body) = get(&pool, &page(case)).await;
    assert_eq!(
        next_step(&body),
        (
            format!("/cases/{case}/entries").as_str(),
            "Einnahmen und Ausgaben erfassen"
        )
    );
    assert!(body.contains("1 von 3 Schritten erledigt"));
}

#[sqlx::test]
async fn a_calculated_case_shows_the_engines_figures(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(&pool, tenant, case, &[]).await;
    add(
        &pool,
        tenant,
        case,
        EntryKind::Receipt,
        Date::constant(2026, 3, 1),
        3_000_000,
    )
    .await;
    add(
        &pool,
        tenant,
        case,
        EntryKind::Expense,
        Date::constant(2026, 4, 1),
        600_000,
    )
    .await;
    let (_, body) = get(&pool, &page(case)).await;
    assert_eq!(
        next_step(&body),
        (
            format!("/cases/{case}/calculation").as_str(),
            "Berechnung prüfen"
        )
    );
    assert!(body.contains("3 von 3 Schritten erledigt"));
    // 30,000 - 6,000 = 24,000; bars on the receipts' scale.
    assert!(body.contains("30.000,00\u{a0}€"));
    assert!(body.contains("6.000,00\u{a0}€"));
    assert!(body.contains("24.000,00\u{a0}€"));
    assert!(body.contains(r#"class="bar bar-profit" min="0" max="3000000" value="2400000""#));
    assert!(body.contains("berechnet, aus 1 Einnahme"));
    assert!(body.contains(&format!(
        r#"href="/cases/{case}/calculation#months-title">Einnahmen und Ausgaben je Monat ansehen"#
    )));
    assert!(!body.contains("Nicht ermittelt"));
}

#[sqlx::test]
async fn payments_outside_the_year_are_to_be_checked(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(&pool, tenant, case, &[]).await;
    add(
        &pool,
        tenant,
        case,
        EntryKind::Receipt,
        Date::constant(2026, 3, 1),
        100_000,
    )
    .await;
    add(
        &pool,
        tenant,
        case,
        EntryKind::Receipt,
        Date::constant(2025, 12, 31),
        50_000,
    )
    .await;
    let (_, body) = get(&pool, &page(case)).await;
    assert_eq!(
        next_step(&body),
        (format!("/cases/{case}/entries").as_str(), "Einträge prüfen")
    );
    // The recorded sum includes both, and says so; no profit.
    assert!(body.contains("1.500,00\u{a0}€"));
    assert!(body.contains("erfasst, aus 2 Einnahmen"));
    assert!(body.contains("Nicht ermittelt"));
}

#[sqlx::test]
async fn an_unsupported_case_has_no_next_step_but_reasons(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    let question = Question::ALL[0];
    let unfitting = if question.supported_answer() {
        Answer::No
    } else {
        Answer::Yes
    };
    answer_all(&pool, tenant, case, &[(question, Some(unfitting))]).await;
    let (_, body) = get(&pool, &page(case)).await;
    assert!(!body.contains("Nächster Schritt"));
    assert!(body.contains("Nicht unterstützt"));
    assert!(body.contains("Diese Antwort liegt außerhalb des unterstützten Umfangs."));
    assert!(body.contains("Nicht möglich"));
}

#[sqlx::test]
async fn an_unsupported_year_has_no_next_step(pool: PgPool) {
    let (_, case) = new_case(&pool, 2019).await;
    let (_, body) = get(&pool, &page(case)).await;
    assert!(!body.contains("Nächster Schritt"));
    assert!(body.contains("Für das Steuerjahr 2019 hat SteuerWork keine Regeln."));
}

#[sqlx::test]
async fn unknown_and_foreign_cases_are_not_found(pool: PgPool) {
    // The app serves the only tenant there is when it starts.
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
    for path in [
        page(foreign),
        "/cases/00000000-0000-0000-0000-000000000000".to_owned(),
        "/cases/unknown-case".to_owned(),
    ] {
        let (status, body) = send(app.clone(), &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(!body.contains("Fremder Fall"));
    }
}

#[sqlx::test]
async fn the_case_list_links_to_each_cases_overview(pool: PgPool) {
    let (_, case) = new_case(&pool, 2026).await;
    let (_, body) = get(&pool, "/").await;
    assert!(body.contains(&format!(r#"<a href="/cases/{case}">Beispielfall</a>"#)));
}

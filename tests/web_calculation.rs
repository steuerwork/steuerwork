//! The calculation page through the web interface.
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

fn entry(kind: EntryKind, paid_on: Date, cents: i64) -> Entry {
    Entry {
        reference: None,
        kind,
        paid_on,
        amount: PaymentAmount::new(Eur::from_cents(cents)).unwrap(),
        description: Some(Description::parse("Beispiel").unwrap()),
    }
}

async fn add(pool: &PgPool, tenant: TenantId, case: CaseId, entry: &Entry) -> entries::EntryId {
    let id = entries::new_id(pool).await.unwrap();
    entries::create(pool, tenant, case, id, entry)
        .await
        .unwrap();
    id
}

fn page(case: CaseId) -> String {
    format!("/cases/{case}/calculation")
}

#[sqlx::test]
async fn an_eligible_case_shows_profit_trace_sources_and_assumptions(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(&pool, tenant, case, &[]).await;
    let receipt = |month, cents| entry(EntryKind::Receipt, Date::constant(2026, month, 15), cents);
    let expense = |month, cents| entry(EntryKind::Expense, Date::constant(2026, month, 15), cents);
    let march = add(&pool, tenant, case, &receipt(3, 1_800_000)).await;
    add(&pool, tenant, case, &receipt(9, 1_200_000)).await;
    let november = add(&pool, tenant, case, &expense(11, 150_000)).await;
    // Recorded as 450.00, corrected to 4,500.00: only the correction counts.
    let corrected = add(&pool, tenant, case, &expense(4, 45_000)).await;
    entries::correct(&pool, tenant, case, corrected, 1, &expense(4, 450_000))
        .await
        .unwrap();
    // A cancelled receipt does not count at all.
    let cancelled = receipt(5, 99_900);
    let id = add(&pool, tenant, case, &cancelled).await;
    entries::cancel(&pool, tenant, case, id, 1, &cancelled)
        .await
        .unwrap();

    let (status, body) = get(&pool, &page(case)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<h1>Berechnung</h1>"));
    assert!(body.contains(&format!(
        r#"<a href="/cases/{case}/calculation" aria-current="page">Berechnung</a>"#
    )));
    assert!(body.contains("Vorschau: nur der Gewinn"));
    // The table is named for screen readers; the card heading names it on screen.
    assert!(body.contains(r#"<caption class="visually-hidden">Berechnung des Gewinns</caption>"#));
    // 18,000 + 12,000 = 30,000; 4,500 + 1,500 = 6,000; 30,000 − 6,000.
    assert!(body.contains(
        r##"<a href="#receipts">Betriebseinnahmen</a> <span class="muted">(2 Einnahmen)</span>"##
    ));
    assert!(body.contains(
        r##"<a href="#expenses">abzüglich Betriebsausgaben</a> <span class="muted">(2 Ausgaben)</span>"##
    ));
    assert!(body.contains(r##"<a href="#profit">Gewinn</a>"##));
    assert!(body.contains("30.000,00\u{a0}€"));
    assert!(body.contains("6.000,00\u{a0}€"));
    assert!(body.contains("24.000,00\u{a0}€"));
    assert!(!body.contains("999,00"));
    // Bars in cents, all to the scale of the larger sum, the receipts.
    for (series, cents) in [
        ("receipts", 3_000_000),
        ("expenses", 600_000),
        ("profit", 2_400_000),
    ] {
        assert!(
            body.contains(&format!(
                r#"<meter class="bar bar-{series}" min="0" max="3000000" value="{cents}" aria-hidden="true"></meter>"#
            )),
            "{series}"
        );
    }
    // Each step has the anchor its line links to, and lists its payments
    // with links to them: the correction, not the first version, and not
    // the cancelled receipt.
    for step in ["receipts", "expenses", "profit"] {
        assert!(body.contains(&format!(r#"<li id="{step}">"#)), "{step}");
    }
    assert!(body.contains("<summary>2 Einnahmen anzeigen</summary>"));
    assert!(body.contains("<summary>2 Ausgaben anzeigen</summary>"));
    assert!(body.contains(&format!(
        r#"<a href="/cases/{case}/entries/{march}">Beispiel</a>"#
    )));
    assert!(body.contains(&format!(
        r#"<a href="/cases/{case}/entries/{corrected}">Beispiel</a>"#
    )));
    assert!(body.contains(&format!("/cases/{case}/entries/{november}")));
    assert!(!body.contains(&format!("/cases/{case}/entries/{id}")));
    assert!(body.contains("4.500,00\u{a0}€"));
    assert!(!body.contains("450,00\u{a0}€"));
    assert!(body.contains("15.03.2026"));
    for rule in ["eur.receipts-in-year", "eur.expenses-in-year", "eur.profit"] {
        assert!(
            body.contains(&format!("<code>{rule}</code>, Version 1")),
            "{rule}"
        );
    }
    for citation in [
        "§ 11 Abs. 1 Satz 1 EStG",
        "§ 11 Abs. 2 Satz 1 EStG",
        "§ 4 Abs. 3 Satz 1 EStG",
    ] {
        assert!(body.contains(citation), "{citation}");
    }
    assert!(body.contains(
        r#"<a href="https://www.gesetze-im-internet.de/estg/__4.html" rel="noopener noreferrer">"#
    ));
    assert!(body.contains("(Gesetze im Internet, externer Link, abgerufen am 03.12.2026)"));
    assert!(body.contains("Alle Zahlungen des Jahres sind erfasst, keine doppelt."));
    assert!(body.contains(
        "Jeder Eintrag ist eine Zahlung für die freiberufliche Tätigkeit, keine private."
    ));
    assert!(!body.contains("Nicht ermittelt"));
}

#[sqlx::test]
async fn a_loss_is_shown_with_its_sign(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(&pool, tenant, case, &[]).await;
    let day = Date::constant(2026, 6, 1);
    add(
        &pool,
        tenant,
        case,
        &entry(EntryKind::Receipt, day, 100_000),
    )
    .await;
    add(
        &pool,
        tenant,
        case,
        &entry(EntryKind::Expense, day, 250_050),
    )
    .await;

    let (_, body) = get(&pool, &page(case)).await;
    // 1,000.00 − 2,500.50 = −1,500.50.
    assert!(body.contains(r##"<a href="#profit">Verlust</a>"##));
    assert!(body.contains("−1.500,50\u{a0}€"));
    // The loss bar shows its size, to the scale of the expenses.
    assert!(body.contains(
        r#"<meter class="bar bar-loss" min="0" max="250050" value="150050" aria-hidden="true"></meter>"#
    ));
}

#[sqlx::test]
async fn without_entries_the_profit_is_zero_with_its_assumption(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(&pool, tenant, case, &[]).await;

    let (_, body) = get(&pool, &page(case)).await;
    assert!(body.contains("(keine Einnahmen)"));
    assert!(body.contains("(keine Ausgaben)"));
    assert!(body.contains(r##"<a href="#profit">Gewinn</a>"##));
    // Empty bars, and no list of payments to open.
    assert!(body.contains(
        r#"<meter class="bar bar-profit" min="0" max="1" value="0" aria-hidden="true"></meter>"#
    ));
    assert!(!body.contains(r#"<details class="payments"#));
    assert!(body.contains("Alle Zahlungen des Jahres sind erfasst"));
}

#[sqlx::test]
async fn an_unanswered_interview_blocks_without_a_number(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    add(
        &pool,
        tenant,
        case,
        &entry(EntryKind::Receipt, Date::constant(2026, 1, 2), 100_000),
    )
    .await;

    let (status, body) = get(&pool, &page(case)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("Noch keine Berechnung möglich"));
    assert!(body.contains("16 Fragen im Steuerinterview sind noch nicht beantwortet."));
    assert!(body.contains(&format!(
        r#"<a href="/cases/{case}/interview">Zum Steuerinterview</a>"#
    )));
    assert!(body.contains("Nicht ermittelt"));
    assert!(!body.contains("1.000,00"));
    assert!(!body.contains("Rechenweg"));
}

#[sqlx::test]
async fn unknown_and_missing_answers_are_named(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(
        &pool,
        tenant,
        case,
        &[
            (Question::MixedUse, Some(Answer::Unknown)),
            (Question::Loans, None),
        ],
    )
    .await;

    let (_, body) = get(&pool, &page(case)).await;
    assert!(body.contains("Noch keine Berechnung möglich"));
    assert!(body.contains("Eine Frage im Steuerinterview ist noch nicht beantwortet."));
    assert!(body.contains("mit „Weiß nicht“ beantwortet und muss erst geklärt werden."));
    assert!(body.contains("Nicht ermittelt"));
}

#[sqlx::test]
async fn an_answer_outside_the_scope_rules_the_case_out(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(
        &pool,
        tenant,
        case,
        &[(Question::LongLivedAssets, Some(Answer::Yes))],
    )
    .await;

    let (_, body) = get(&pool, &page(case)).await;
    assert!(body.contains("status-danger"));
    assert!(body.contains("Keine Berechnung möglich"));
    assert!(body.contains("Diese Antwort liegt außerhalb des unterstützten Umfangs."));
    assert!(body.contains("Nicht ermittelt"));
}

#[sqlx::test]
async fn a_year_without_rules_is_explained(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2025).await;
    answer_all(&pool, tenant, case, &[]).await;

    let (_, body) = get(&pool, &page(case)).await;
    assert!(body.contains("Keine Berechnung möglich"));
    assert!(body.contains("Für das Steuerjahr 2025 hat SteuerWork keine Regeln."));
    assert!(body.contains("Nicht ermittelt"));
}

#[sqlx::test]
async fn an_entry_from_another_year_blocks(pool: PgPool) {
    // The entry form refuses such dates; this one arrives by other means.
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(&pool, tenant, case, &[]).await;
    add(
        &pool,
        tenant,
        case,
        &entry(EntryKind::Receipt, Date::constant(2027, 1, 5), 50_000),
    )
    .await;

    let (_, body) = get(&pool, &page(case)).await;
    assert!(body.contains("Ein Eintrag mit einem Zahlungsdatum außerhalb des Steuerjahres 2026."));
    assert!(body.contains("Nicht ermittelt"));
}

#[sqlx::test]
async fn the_entries_page_links_to_the_calculation(pool: PgPool) {
    let (_, case) = new_case(&pool, 2026).await;
    let (_, body) = get(&pool, &format!("/cases/{case}/entries")).await;
    assert!(body.contains(&format!(
        r#"Den Gewinn zeigt die
    <a href="/cases/{case}/calculation">Berechnung</a>."#
    )));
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
        "/cases/00000000-0000-0000-0000-000000000000/calculation".to_owned(),
        "/cases/unknown-case/calculation".to_owned(),
    ] {
        let (status, body) = send(app.clone(), &path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert!(!body.contains("Fremder Fall"));
    }
}

#[sqlx::test]
async fn the_trace_links_its_explanation_once_with_the_way_back(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(&pool, tenant, case, &[]).await;

    let (_, body) = get(&pool, &page(case)).await;
    let link = format!(
        r#"<a href="/knowledge/eur-gewinn?back=%2Fcases%2F{case}%2Fcalculation">Erklärung im Steuerwissen: Gewinn in der Einnahmenüberschussrechnung</a>"#
    );
    assert_eq!(body.matches(&link).count(), 1, "{body}");
}

/// The cells of one month's row in the monthly table, from its row header
/// to the end of the row.
fn month_row<'a>(body: &'a str, month: &str) -> &'a str {
    let start = body
        .find(&format!(r#"<span class="month-name">{month}</span>"#))
        .or_else(|| body.find(&format!(r#"<th scope="row">{month}</th>"#)))
        .unwrap_or_else(|| panic!("no row {month}"));
    let end = body[start..].find("</tr>").unwrap() + start;
    &body[start..end]
}

#[sqlx::test]
async fn receipts_and_expenses_are_charted_per_month(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(&pool, tenant, case, &[]).await;
    let payment = |kind, month, day, cents| entry(kind, Date::constant(2026, month, day), cents);
    add(
        &pool,
        tenant,
        case,
        &payment(EntryKind::Receipt, 1, 15, 10_000),
    )
    .await;
    add(
        &pool,
        tenant,
        case,
        &payment(EntryKind::Receipt, 1, 31, 5_000),
    )
    .await;
    add(
        &pool,
        tenant,
        case,
        &payment(EntryKind::Receipt, 3, 1, 20_000),
    )
    .await;
    add(
        &pool,
        tenant,
        case,
        &payment(EntryKind::Expense, 3, 31, 3_000),
    )
    .await;
    // A cancelled payment is not charted.
    let cancelled = payment(EntryKind::Receipt, 2, 10, 99_900);
    let id = add(&pool, tenant, case, &cancelled).await;
    entries::cancel(&pool, tenant, case, id, 1, &cancelled)
        .await
        .unwrap();

    let (_, body) = get(&pool, &page(case)).await;
    assert!(body.contains(r#"<h2 id="months-title">Einnahmen und Ausgaben je Monat</h2>"#));
    for month in [
        "Januar",
        "Februar",
        "März",
        "April",
        "Mai",
        "Juni",
        "Juli",
        "August",
        "September",
        "Oktober",
        "November",
        "Dezember",
    ] {
        month_row(&body, month);
    }
    // January: 100.00 + 50.00 = 150.00 received; the scale is the largest
    // month, March's 200.00.
    let january = month_row(&body, "Januar");
    assert!(january.contains("150,00\u{a0}€"), "{january}");
    assert!(january.contains(
        r#"<meter class="bar bar-receipts" min="0" max="20000" value="15000" aria-hidden="true">"#
    ));
    assert!(january.contains(r#"<span class="muted">keine</span>"#));
    assert!(january.contains(
        r#"<meter class="bar bar-expenses" min="0" max="20000" value="0" aria-hidden="true">"#
    ));
    let february = month_row(&body, "Februar");
    assert_eq!(february.matches("keine").count(), 2, "{february}");
    let march = month_row(&body, "März");
    assert!(
        march.contains("200,00\u{a0}€") && march.contains("30,00\u{a0}€"),
        "{march}"
    );
    assert!(march.contains(r#"value="20000""#) && march.contains(r#"value="3000""#));
    // The year: 150.00 + 200.00 = 350.00 received, 30.00 paid.
    let year = month_row(&body, "Jahr");
    assert!(
        year.contains("350,00\u{a0}€") && year.contains("30,00\u{a0}€"),
        "{year}"
    );
}

#[sqlx::test]
async fn without_payments_there_is_no_monthly_chart(pool: PgPool) {
    let (tenant, case) = new_case(&pool, 2026).await;
    answer_all(&pool, tenant, case, &[]).await;
    let (_, body) = get(&pool, &page(case)).await;
    assert!(!body.contains("je Monat"));
}

//! The eligibility interview through the web interface.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::PgPool;
use steuerwork::domain::case::CaseLabel;
use steuerwork::domain::period::TaxYear;
use steuerwork::persistence::{self, cases};
use tower::ServiceExt;

/// Every question's page, in interview order, with the answer that fits
/// the supported scope.
const FITTING: [(&str, &str); 16] = [
    ("sole-proprietor", "yes"),
    ("resident-all-year", "yes"),
    ("freelance", "yes"),
    ("single-activity", "yes"),
    ("established-all-year", "yes"),
    ("cash-basis-accounting", "yes"),
    ("small-business-all-year", "yes"),
    ("vat-despite-small-business", "no"),
    ("foreign-transactions", "no"),
    ("non-cash-receipts", "no"),
    ("pass-through-items", "no"),
    ("long-lived-assets", "no"),
    ("mixed-use", "no"),
    ("special-expenses", "no"),
    ("loans", "no"),
    ("year-boundary-payments", "no"),
];

/// The theme switcher has a checked radio button of its own.
fn assert_no_choice_selected(body: &str) {
    for value in ["yes", "no", "unknown"] {
        assert!(
            !body.contains(&format!(r#"value="{value}" checked"#)),
            "{value}"
        );
    }
    assert!(body.contains(r#"value="yes">"#));
}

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

/// Creates a case and returns the path of its interview.
async fn new_case(pool: &PgPool, year: Option<i32>) -> String {
    let tenant = persistence::single_tenant(pool).await.unwrap();
    let label = CaseLabel::parse("Beispielfall").unwrap();
    match year {
        Some(year) => {
            let id = cases::create(pool, tenant, &label, TaxYear::new(year).unwrap())
                .await
                .unwrap();
            format!("/cases/{id}/interview")
        }
        None => {
            let id: uuid::Uuid = sqlx::query_scalar(
                "INSERT INTO tax_case (tenant_id, label) SELECT id, 'Ohne Jahr' FROM tenant RETURNING id",
            )
            .fetch_one(pool)
            .await
            .unwrap();
            format!("/cases/{id}/interview")
        }
    }
}

async fn answer(pool: &PgPool, interview: &str, slug: &str, previous: &str, choice: &str) -> Reply {
    post(
        pool,
        &format!("{interview}/{slug}"),
        &format!("previous={previous}&answer={choice}"),
    )
    .await
}

#[sqlx::test]
async fn a_new_case_starts_with_every_question_open(pool: PgPool) {
    let interview = new_case(&pool, Some(2026)).await;
    let reply = get(&pool, &interview).await;
    assert_eq!(reply.status, StatusCode::OK);
    let body = reply.body;
    assert!(body.contains("Steuerfall: <strong>Beispielfall</strong>"));
    assert!(body.contains("Steuerjahr 2026"));
    assert!(body.contains("Noch offen"));
    assert!(body.contains("0 von 16 Fragen beantwortet"));
    assert!(body.contains(&format!(
        r#"<a class="button" href="{interview}/sole-proprietor">Steuerinterview beginnen</a>"#
    )));
    assert_eq!(body.matches("Antwort: Noch nicht beantwortet").count(), 16);
    assert!(body.contains(r#"aria-current="page">Steuerinterview</a>"#));
}

#[sqlx::test]
async fn an_unanswered_question_has_no_choice_selected(pool: PgPool) {
    let interview = new_case(&pool, Some(2026)).await;
    let body = get(&pool, &format!("{interview}/established-all-year"))
        .await
        .body;
    assert!(body.contains("Frage 5 von 16"));
    assert!(body.contains(
        "<h1>Bestand die Tätigkeit schon vor 2026 und lief sie das ganze Jahr 2026 weiter?</h1>"
    ));
    assert!(body.contains(r#"name="previous" value="""#));
    assert_no_choice_selected(&body);
    assert!(body.contains("Warum diese Frage?"));
    assert!(body.contains("noch nicht fachlich geprüft"));
}

#[sqlx::test]
async fn the_help_names_each_source_with_its_publisher_and_version(pool: PgPool) {
    let interview = new_case(&pool, Some(2026)).await;
    let body = get(&pool, &format!("{interview}/cash-basis-accounting"))
        .await
        .body;
    assert!(body.contains(
        r#"<a href="https://www.gesetze-im-internet.de/estg/__4.html" rel="noopener noreferrer">§ 4 EStG</a> <span class="muted">(Gesetze im Internet, externer Link, aktuelle Fassung)</span>"#
    ));
    assert!(body.contains("Die aktuelle Fassung gilt nicht für jedes Steuerjahr."));
}

#[sqlx::test]
async fn an_eligible_case_advances_through_every_question(pool: PgPool) {
    let interview = new_case(&pool, Some(2026)).await;
    for (index, (slug, choice)) in FITTING.iter().enumerate() {
        let reply = answer(&pool, &interview, slug, "", choice).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER, "{slug}");
        let expected = match FITTING.get(index + 1) {
            Some((next, _)) => format!("{interview}/{next}"),
            None => interview.clone(),
        };
        assert_eq!(reply.location.as_deref(), Some(expected.as_str()), "{slug}");
    }

    let body = get(&pool, &interview).await.body;
    assert!(body.contains("Im unterstützten Umfang"));
    assert!(!body.contains("Steuerinterview fortsetzen"));
    assert_eq!(body.matches("Passt").count(), 16);

    // A saved answer is shown as saved and selected.
    let body = get(&pool, &format!("{interview}/loans")).await.body;
    assert!(body.contains("Gespeicherte Antwort: Nein"));
    assert!(body.contains(r#"value="no" checked"#));
    assert!(body.contains(r#"name="previous" value="no""#));
}

#[sqlx::test]
async fn an_answer_outside_the_scope_blocks_and_explains(pool: PgPool) {
    let interview = new_case(&pool, Some(2026)).await;
    let reply = answer(&pool, &interview, "mixed-use", "", "yes").await;
    // Back to the same question, which now explains the consequence.
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    let page = format!("{interview}/mixed-use");
    assert_eq!(reply.location.as_deref(), Some(page.as_str()));

    let body = get(&pool, &page).await.body;
    assert!(body.contains("Nicht unterstützt"));
    assert!(body.contains("Gespeicherte Antwort: Ja"));
    assert!(body.contains("lässt sie sich unten ändern"));

    let body = get(&pool, &interview).await.body;
    assert!(body.contains("Nicht unterstützt"));
    assert!(body.contains("Eine Berechnung ist dafür nicht möglich."));
    assert!(body.contains("Mein ELSTER"));

    // Correcting the answer lifts the block.
    let reply = answer(&pool, &interview, "mixed-use", "yes", "no").await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    let body = get(&pool, &interview).await.body;
    assert!(!body.contains("Nicht unterstützt"));
}

#[sqlx::test]
async fn unknown_blocks_until_cleared_up(pool: PgPool) {
    let interview = new_case(&pool, Some(2026)).await;
    for (slug, choice) in FITTING {
        let choice = if slug == "freelance" {
            "unknown"
        } else {
            choice
        };
        answer(&pool, &interview, slug, "", choice).await;
    }
    let body = get(&pool, &format!("{interview}/freelance")).await.body;
    assert!(body.contains("Noch ungeklärt"));
    assert!(body.contains(r#"value="unknown" checked"#));

    let body = get(&pool, &interview).await.body;
    assert!(body.contains("Noch offen"));
    assert!(!body.contains("Im unterstützten Umfang"));
    assert!(body.contains(&format!(
        r#"<a class="button" href="{interview}/freelance">Steuerinterview fortsetzen</a>"#
    )));
    assert!(body.contains("Ungeklärt"));

    answer(&pool, &interview, "freelance", "unknown", "yes").await;
    assert!(
        get(&pool, &interview)
            .await
            .body
            .contains("Im unterstützten Umfang")
    );
}

#[sqlx::test]
async fn submitting_without_a_choice_is_explained(pool: PgPool) {
    let interview = new_case(&pool, Some(2026)).await;
    let reply = post(
        &pool,
        &format!("{interview}/resident-all-year"),
        "previous=",
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let body = reply.body;
    assert!(
        body.contains(
            "<title>Fehler: Wohnsitz in Deutschland – Steuerinterview – SteuerWork</title>"
        )
    );
    assert!(body.contains(r##"<a href="#answer-yes">Eine Antwort auswählen.</a>"##));
    assert!(body.contains(r#"aria-describedby="question-hint answer-error""#));
    assert_no_choice_selected(&body);
    assert!(
        get(&pool, &interview)
            .await
            .body
            .contains("0 von 16 Fragen beantwortet")
    );
}

#[sqlx::test]
async fn a_change_made_elsewhere_is_not_overwritten(pool: PgPool) {
    let interview = new_case(&pool, Some(2026)).await;
    // Two tabs show the unanswered question; the first one saves "Ja".
    answer(&pool, &interview, "loans", "", "yes").await;
    // The second still believes it is unanswered.
    let reply = answer(&pool, &interview, "loans", "", "no").await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.body.contains("inzwischen an anderer Stelle geändert"));
    assert!(reply.body.contains(r#"value="yes" checked"#));
    assert!(reply.body.contains(r#"name="previous" value="yes""#));

    // Based on what is stored now, the change goes through.
    let reply = answer(&pool, &interview, "loans", "yes", "no").await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    // And a stale page based on "Ja" can no longer overwrite it.
    let reply = answer(&pool, &interview, "loans", "yes", "unknown").await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

#[sqlx::test]
async fn tampered_values_are_refused(pool: PgPool) {
    let interview = new_case(&pool, Some(2026)).await;
    for form in ["previous=&answer=vielleicht", "previous=egal&answer=yes"] {
        let reply = post(&pool, &format!("{interview}/loans"), form).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{form}");
    }
    assert!(
        get(&pool, &interview)
            .await
            .body
            .contains("0 von 16 Fragen beantwortet")
    );
}

#[sqlx::test]
async fn an_unsupported_year_is_explained(pool: PgPool) {
    let interview = new_case(&pool, Some(2025)).await;
    let body = get(&pool, &interview).await.body;
    assert!(body.contains("Nicht unterstützt"));
    assert!(body.contains("Für das Steuerjahr 2025 hat SteuerWork keine Regeln."));
    assert!(body.contains("nur das Steuerjahr 2026"));
    assert!(!body.contains("Steuerinterview beginnen"));
}

#[sqlx::test]
async fn a_case_without_a_year_cannot_be_interviewed(pool: PgPool) {
    let interview = new_case(&pool, None).await;
    let body = get(&pool, &interview).await.body;
    assert!(body.contains("kein Steuerjahr gespeichert"));
    assert!(body.contains("Steuerjahr fehlt"));

    let reply = get(&pool, &format!("{interview}/resident-all-year")).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(reply.location.as_deref(), Some(interview.as_str()));
    let reply = answer(&pool, &interview, "resident-all-year", "", "yes").await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(reply.location.as_deref(), Some(interview.as_str()));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM eligibility_answer")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[sqlx::test]
async fn unknown_cases_and_questions_are_not_found(pool: PgPool) {
    let interview = new_case(&pool, Some(2026)).await;
    let id = interview.split('/').nth(2).unwrap();
    for path in [
        "/cases/unknown-case/interview".to_owned(),
        "/cases/00000000-0000-0000-0000-000000000000/interview".to_owned(),
        // Only the canonical lowercase spelling names the case.
        interview.replace(id, &id.to_uppercase()),
        format!("{interview}/keine-frage"),
    ] {
        assert_eq!(
            get(&pool, &path).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    let reply = answer(&pool, &interview, "keine-frage", "", "yes").await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn another_tenants_case_is_not_found(pool: PgPool) {
    // The app serves the only tenant there is when it starts.
    let app = common::app(pool.clone(), 8080).await;
    let other = persistence::create_tenant(&pool, "Anderer Haushalt")
        .await
        .unwrap();
    let id = cases::create(
        &pool,
        other,
        &CaseLabel::parse("Fremder Fall").unwrap(),
        TaxYear::new(2026).unwrap(),
    )
    .await
    .unwrap();
    let interview = format!("/cases/{id}/interview");

    for request in [
        Request::get(&interview),
        Request::get(format!("{interview}/resident-all-year")),
    ] {
        let request = request
            .header(header::HOST, "localhost:8080")
            .body(Body::empty())
            .unwrap();
        let reply = app.clone().oneshot(request).await.unwrap();
        assert_eq!(reply.status(), StatusCode::NOT_FOUND);
        let body = reply.into_body().collect().await.unwrap().to_bytes();
        assert!(!String::from_utf8_lossy(&body).contains("Fremder Fall"));
    }
    let request = Request::post(format!("{interview}/resident-all-year"))
        .header(header::HOST, "localhost:8080")
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from("previous=&answer=yes"))
        .unwrap();
    let reply = app.oneshot(request).await.unwrap();
    assert_eq!(reply.status(), StatusCode::NOT_FOUND);

    let answers: i64 = sqlx::query_scalar("SELECT count(*) FROM eligibility_answer")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(answers, 0);
}

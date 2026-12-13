//! Listing and creating tax cases through the web interface.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;

async fn send(pool: &PgPool, request: Request<Body>) -> (StatusCode, Option<String>, String) {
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
    (status, location, String::from_utf8(bytes.to_vec()).unwrap())
}

async fn overview(pool: &PgPool) -> String {
    let request = Request::get("/")
        .header(header::HOST, "localhost:8080")
        .body(Body::empty())
        .unwrap();
    let (status, _, body) = send(pool, request).await;
    assert_eq!(status, StatusCode::OK);
    body
}

async fn create(pool: &PgPool, form: &str) -> (StatusCode, Option<String>, String) {
    let request = Request::post("/cases")
        .header(header::HOST, "localhost:8080")
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(form.to_owned()))
        .unwrap();
    send(pool, request).await
}

#[sqlx::test]
async fn without_cases_the_overview_offers_to_create_one(pool: PgPool) {
    let body = overview(&pool).await;
    assert!(body.contains("Ersten Steuerfall anlegen"));
    assert!(body.contains("So geht es"));
    assert!(body.contains(r#"<form class="stack" method="post" action="/cases""#));
    // The year is filled in with the latest year that has rules.
    assert!(body.contains(r#"name="year" value="2026""#), "{body}");
    assert!(body.contains(r#"<label for="label">"#));
    assert!(!body.contains("aria-invalid"));
    assert!(!body.contains("error-summary"));
}

#[sqlx::test]
async fn a_created_case_opens_and_appears_in_the_list(pool: PgPool) {
    let (status, location, _) = create(&pool, "label=+Freiberuflich+2026+&year=+2026+").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let location = location.unwrap();
    let path = location
        .strip_suffix("?created=1")
        .unwrap_or_else(|| panic!("{location}"));
    assert!(path.starts_with("/cases/"), "{location}");

    // The case's overview says it was created, but only right after.
    let request = |uri: &str| {
        Request::get(uri)
            .header(header::HOST, "localhost:8080")
            .body(Body::empty())
            .unwrap()
    };
    let (status, _, page) = send(&pool, request(&location)).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("Steuerfall angelegt"));
    assert!(page.contains("„Freiberuflich 2026“ ist gespeichert."));
    assert!(page.contains(r#"role="status""#));
    let (_, _, page) = send(&pool, request(path)).await;
    assert!(!page.contains("Steuerfall angelegt"));

    let body = overview(&pool).await;
    assert!(body.contains(">Freiberuflich 2026</a>"));
    assert!(body.contains(r#"<span class="muted">Steuerjahr 2026</span>"#));
    assert!(!body.contains("Ersten Steuerfall anlegen"));
    assert!(body.contains("Neuen Steuerfall anlegen"));
    // Where it stands: nothing done yet, the interview comes next.
    assert!(body.contains("0 von 3 Schritten erledigt"));
    assert!(body.contains(">Steuerinterview beginnen</a>"));
}

#[sqlx::test]
async fn labels_are_escaped(pool: PgPool) {
    create(&pool, "label=%3Cscript%3Ex%3C%2Fscript%3E&year=2026").await;
    let body = overview(&pool).await;
    assert!(body.contains(">&#60;script&#62;x&#60;/script&#62;</a>"));
    assert!(!body.contains("<script>"));
}

#[sqlx::test]
async fn an_empty_label_is_explained_and_nothing_is_stored(pool: PgPool) {
    let (status, location, body) = create(&pool, "label=+++&year=2026").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(location, None);
    assert!(body.contains("<title>Fehler: Übersicht – SteuerWork</title>"));
    assert!(body.contains(r#"class="error-summary" tabindex="-1" autofocus"#));
    assert!(body.contains(r##"<a href="#label">Bezeichnung eingeben"##));
    assert!(body.contains(r#"aria-describedby="label-help label-error" aria-invalid="true""#));
    // The entered text stays in the field.
    assert!(body.contains(r#"value="   ""#));
    assert!(body.contains(r#"value="2026""#));
    // The valid year is not marked as an error.
    assert!(!body.contains("year-error"));

    assert!(overview(&pool).await.contains("Ersten Steuerfall anlegen"));
}

#[sqlx::test]
async fn a_long_label_is_refused_and_kept_for_correction(pool: PgPool) {
    let long = "x".repeat(101);
    let (status, _, body) = create(&pool, &format!("label={long}&year=2026")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body.contains("höchstens 100 Zeichen kürzen"));
    assert!(body.contains(&format!(r#"value="{long}""#)));
}

#[sqlx::test]
async fn a_missing_year_is_explained(pool: PgPool) {
    let (status, _, body) = create(&pool, "label=Fall&year=").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body.contains(r##"<a href="#year">Steuerjahr eingeben, zum Beispiel 2026.</a>"##));
    assert!(body.contains(r#"aria-describedby="year-help year-error" aria-invalid="true""#));
    assert!(body.contains(r#"value="Fall""#));
    assert!(!body.contains("label-error"));
}

#[sqlx::test]
async fn an_invalid_year_is_refused_and_kept_for_correction(pool: PgPool) {
    for year in ["26", "20261", "-2026", "zweitausend"] {
        let (status, _, body) = create(&pool, &format!("label=Fall&year={year}")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{year}");
        assert!(
            body.contains("als vierstellige Jahreszahl eingeben"),
            "{year}"
        );
        assert!(body.contains(&format!(r#"value="{year}""#)), "{year}");
    }
    assert!(overview(&pool).await.contains("Ersten Steuerfall anlegen"));
}

#[sqlx::test]
async fn both_errors_are_listed_together(pool: PgPool) {
    let (_, _, body) = create(&pool, "label=&year=").await;
    assert!(body.contains(r##"<a href="#label">"##));
    assert!(body.contains(r##"<a href="#year">"##));
}

#[sqlx::test]
async fn an_unsupported_but_valid_year_is_stored(pool: PgPool) {
    // Whether SteuerWork has rules for a year is decided later, per case.
    let (status, _, _) = create(&pool, "label=Altfall&year=2019").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert!(overview(&pool).await.contains("Steuerjahr 2019"));
}

#[sqlx::test]
async fn a_case_from_before_years_were_asked_shows_the_gap(pool: PgPool) {
    sqlx::query("INSERT INTO tax_case (tenant_id, label) SELECT id, 'Alt' FROM tenant")
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        overview(&pool)
            .await
            .contains(r#"<span class="muted">Steuerjahr fehlt</span>"#)
    );
}

#[sqlx::test]
async fn a_post_without_the_field_is_rejected(pool: PgPool) {
    let (status, _, _) = create(&pool, "").await;
    assert!(status.is_client_error(), "{status}");
    assert!(overview(&pool).await.contains("Ersten Steuerfall anlegen"));
}

/// The list shows each case's profit once calculated, and which cases
/// are outside the supported scope.
#[sqlx::test]
async fn each_case_shows_its_result_or_that_it_is_unsupported(pool: PgPool) {
    use jiff::civil::Date;
    use steuerwork::domain::case::CaseLabel;
    use steuerwork::domain::eligibility::Question;
    use steuerwork::domain::entry::{Description, Entry, EntryKind, PaymentAmount};
    use steuerwork::domain::fact::Fact;
    use steuerwork::domain::money::Eur;
    use steuerwork::domain::period::TaxYear;
    use steuerwork::persistence::eligibility::{self, Answer};
    use steuerwork::persistence::{self, cases, entries};

    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let year = TaxYear::new(2026).unwrap();
    let calculated = cases::create(&pool, tenant, &CaseLabel::parse("Berechnet").unwrap(), year)
        .await
        .unwrap();
    let unsupported = cases::create(
        &pool,
        tenant,
        &CaseLabel::parse("Mit Darlehen").unwrap(),
        year,
    )
    .await
    .unwrap();
    for question in Question::ALL {
        let fitting = if question.supported_answer() {
            Answer::Yes
        } else {
            Answer::No
        };
        eligibility::save(&pool, tenant, calculated, question, Fact::Missing, fitting)
            .await
            .unwrap();
    }
    eligibility::save(
        &pool,
        tenant,
        unsupported,
        Question::Loans,
        Fact::Missing,
        Answer::Yes,
    )
    .await
    .unwrap();
    // 1,500.00 − 250.50 = 1,249.50.
    for (kind, cents) in [(EntryKind::Receipt, 150_000), (EntryKind::Expense, 25_050)] {
        let entry = Entry {
            reference: None,
            kind,
            paid_on: Date::new(2026, 3, 1).unwrap(),
            amount: PaymentAmount::new(Eur::from_cents(cents)).unwrap(),
            description: Some(Description::parse("Zahlung").unwrap()),
        };
        let id = entries::new_id(&pool).await.unwrap();
        entries::create(&pool, tenant, calculated, id, &entry)
            .await
            .unwrap();
    }

    let body = overview(&pool).await;
    assert!(body.contains("3 von 3 Schritten erledigt"), "{body}");
    assert!(body.contains("Gewinn: <strong class=\"amount\">1.249,50\u{a0}€</strong> (Vorschau)"));
    assert!(body.contains("Nicht unterstützt"));
}

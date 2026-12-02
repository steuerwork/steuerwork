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
    assert!(body.contains("Noch kein Steuerfall angelegt."));
    assert!(body.contains(r#"<form class="stack" method="post" action="/cases""#));
    assert!(body.contains(r#"<label for="label">"#));
    assert!(!body.contains("aria-invalid"));
    assert!(!body.contains("error-summary"));
}

#[sqlx::test]
async fn a_created_case_appears_in_the_overview(pool: PgPool) {
    let (status, location, _) = create(&pool, "label=+Freiberuflich+2026+").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(location.as_deref(), Some("/"));

    let body = overview(&pool).await;
    assert!(body.contains("<li>Freiberuflich 2026</li>"));
    assert!(!body.contains("Noch kein Steuerfall angelegt."));
}

#[sqlx::test]
async fn labels_are_escaped(pool: PgPool) {
    create(&pool, "label=%3Cscript%3Ex%3C%2Fscript%3E").await;
    let body = overview(&pool).await;
    assert!(body.contains("<li>&#60;script&#62;x&#60;/script&#62;</li>"));
    assert!(!body.contains("<script>"));
}

#[sqlx::test]
async fn an_empty_label_is_explained_and_nothing_is_stored(pool: PgPool) {
    let (status, location, body) = create(&pool, "label=+++").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(location, None);
    assert!(body.contains("<title>Fehler: Übersicht – SteuerWork</title>"));
    assert!(body.contains(r#"class="error-summary" tabindex="-1" autofocus"#));
    assert!(body.contains(r##"<a href="#label">Bezeichnung eingeben"##));
    assert!(body.contains(r#"aria-describedby="label-help label-error" aria-invalid="true""#));
    // The entered text stays in the field.
    assert!(body.contains(r#"value="   ""#));

    assert!(
        overview(&pool)
            .await
            .contains("Noch kein Steuerfall angelegt.")
    );
}

#[sqlx::test]
async fn a_long_label_is_refused_and_kept_for_correction(pool: PgPool) {
    let long = "x".repeat(101);
    let (status, _, body) = create(&pool, &format!("label={long}")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(body.contains("höchstens 100 Zeichen kürzen"));
    assert!(body.contains(&format!(r#"value="{long}""#)));
}

#[sqlx::test]
async fn a_post_without_the_field_is_rejected(pool: PgPool) {
    let (status, _, _) = create(&pool, "").await;
    assert!(status.is_client_error(), "{status}");
    assert!(
        overview(&pool)
            .await
            .contains("Noch kein Steuerfall angelegt.")
    );
}

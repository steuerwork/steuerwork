//! Choosing the colour theme without JavaScript.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;

async fn page_with_cookie(pool: &PgPool, cookie: Option<&str>) -> String {
    let mut request = Request::get("/").header(header::HOST, "localhost:8080");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let response = common::app(pool.clone(), 8080)
        .await
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

async fn choose(pool: &PgPool, form: &str) -> axum::http::Response<Body> {
    let request = Request::post("/theme")
        .header(header::HOST, "localhost:8080")
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(form.to_owned()))
        .unwrap();
    common::app(pool.clone(), 8080)
        .await
        .oneshot(request)
        .await
        .unwrap()
}

#[sqlx::test]
async fn without_cookie_the_page_follows_the_system(pool: PgPool) {
    let page = page_with_cookie(&pool, None).await;
    assert!(page.contains(r#"<html lang="de">"#));
    assert!(page.contains(r#"value="system" checked"#));
    assert!(page.contains("<span>System</span>"));
}

#[sqlx::test]
async fn cookie_sets_the_theme_on_the_root_element(pool: PgPool) {
    let dark = page_with_cookie(&pool, Some("theme=dark")).await;
    assert!(dark.contains(r#"<html lang="de" data-theme="dark">"#));
    assert!(dark.contains(r#"value="dark" checked"#));
    assert!(dark.contains("<span>Dunkel</span>"));

    let light = page_with_cookie(&pool, Some("andere=1; theme=light")).await;
    assert!(light.contains(r#"<html lang="de" data-theme="light">"#));
    assert!(light.contains("<span>Hell</span>"));
}

#[sqlx::test]
async fn unknown_cookie_values_fall_back_to_system(pool: PgPool) {
    let page = page_with_cookie(&pool, Some(r#"theme="><script>"#)).await;
    assert!(page.contains(r#"<html lang="de">"#));
    assert!(!page.contains("<script>"));
}

#[sqlx::test]
async fn switcher_offers_three_modes_in_a_native_form(pool: PgPool) {
    let page = page_with_cookie(&pool, None).await;
    assert!(page.contains(r#"<form method="post" action="/theme">"#));
    assert!(page.contains("<legend>Darstellung</legend>"));
    for value in ["system", "light", "dark"] {
        assert!(page.contains(&format!(r#"name="theme" value="{value}""#)));
    }
    assert!(page.contains(r#"<span class="visually-hidden">Darstellung:</span>"#));
    assert!(!page.contains("<script"));
}

#[sqlx::test]
async fn choosing_sets_a_cookie_and_returns_to_the_page(pool: PgPool) {
    let response = choose(&pool, "theme=dark&back=%2F").await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[header::LOCATION], "/");
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.starts_with("theme=dark;"));
    for attribute in ["Path=/", "SameSite=Lax", "HttpOnly", "Max-Age="] {
        assert!(cookie.contains(attribute), "{attribute}");
    }
}

#[sqlx::test]
async fn system_is_stored_explicitly(pool: PgPool) {
    let response = choose(&pool, "theme=system&back=%2F").await;
    let cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.starts_with("theme=system;"));
}

#[sqlx::test]
async fn never_redirects_to_another_site(pool: PgPool) {
    for target in [
        "https%3A%2F%2Fattacker.example%2F",
        "%2F%2Fattacker.example",
        "",
    ] {
        let response = choose(&pool, &format!("theme=light&back={target}")).await;
        assert_eq!(response.headers()[header::LOCATION], "/", "{target}");
    }
}

#[sqlx::test]
async fn rejects_unknown_modes(pool: PgPool) {
    let response = choose(&pool, "theme=sepia&back=%2F").await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(!response.headers().contains_key(header::SET_COOKIE));
}

//! Responses of the web interface, checked without opening a socket.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;

const PORT: u16 = 8080;

async fn send(
    pool: &PgPool,
    request: Request<Body>,
) -> (StatusCode, axum::http::HeaderMap, String) {
    let response = common::app(pool.clone(), PORT)
        .await
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    )
}

async fn get(pool: &PgPool, uri: &str) -> (StatusCode, axum::http::HeaderMap, String) {
    send(
        pool,
        Request::get(uri)
            .header(header::HOST, "127.0.0.1:8080")
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

#[sqlx::test]
async fn overview_is_a_german_html_page(pool: PgPool) {
    let (status, headers, body) = get(&pool, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    assert!(body.contains(r#"<html lang="de">"#));
    assert!(body.contains("<h1>Übersicht</h1>"));
    assert!(body.contains(r#"aria-current="page""#));
}

#[sqlx::test]
async fn overview_states_preview_limits(pool: PgPool) {
    let (_, _, body) = get(&pool, "/").await;
    assert!(body.contains("Vorschau mit kleinem Umfang"));
    assert!(body.contains("Eine Steuererklärung entsteht hier noch nicht"));
    assert!(body.contains("nichts wird an das Finanzamt übermittelt"));
}

#[sqlx::test]
async fn every_page_names_licence_and_source(pool: PgPool) {
    let (_, _, body) = get(&pool, "/").await;
    assert!(body.contains("AGPL</abbr>-3.0-only"));
    assert!(body.contains(
        r#"<a href="https://github.com/steuerwork/steuerwork" rel="noopener noreferrer">"#
    ));
}

#[sqlx::test]
async fn pages_load_no_resources_from_other_origins(pool: PgPool) {
    let (_, _, body) = get(&pool, "/").await;
    for attribute in ["src=", "href="] {
        for (index, _) in body.match_indices(attribute) {
            let value = &body[index + attribute.len()..];
            let is_source_link = value.starts_with("\"https://github.com/steuerwork/steuerwork\"");
            assert!(
                value.starts_with("\"/") || value.starts_with("\"#") || is_source_link,
                "unexpected reference: {}",
                &value[..value.len().min(60)]
            );
        }
    }
}

#[sqlx::test]
async fn stylesheets_are_served_as_css(pool: PgPool) {
    for path in ["/static/css/tokens.css", "/static/css/base.css"] {
        let (status, headers, body) = get(&pool, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers[header::CONTENT_TYPE], "text/css; charset=utf-8");
        assert!(body.contains("--sw-"), "{path}");
    }
}

#[sqlx::test]
async fn page_scripts_are_served_as_javascript(pool: PgPool) {
    let (status, headers, body) = get(&pool, "/static/js/entry-table.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers[header::CONTENT_TYPE],
        "text/javascript; charset=utf-8"
    );
    assert!(body.contains("entry-column-widths"));

    let (status, headers, body) = get(&pool, "/static/js/submit-once.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        headers[header::CONTENT_TYPE],
        "text/javascript; charset=utf-8"
    );
    assert!(body.contains("RELEASE_AFTER_MS"));
}

#[sqlx::test]
async fn every_page_sends_its_forms_once(pool: PgPool) {
    let (_, _, page) = get(&pool, "/").await;
    assert!(page.contains(r#"<script type="module" src="/static/js/submit-once.js"></script>"#));
}

#[sqlx::test]
async fn stylesheets_never_uppercase_text(pool: PgPool) {
    for path in ["/static/css/tokens.css", "/static/css/base.css"] {
        let (_, _, body) = get(&pool, path).await;
        assert!(!without_comments(&body).contains("uppercase"), "{path}");
    }
}

#[sqlx::test]
async fn cabin_is_served_locally_with_its_licence(pool: PgPool) {
    for path in [
        "/static/fonts/cabin/Cabin-Variable.woff2",
        "/static/fonts/cabin/Cabin-Italic-Variable.woff2",
    ] {
        let (status, headers, body) = get(&pool, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers[header::CONTENT_TYPE], "font/woff2");
        assert!(body.starts_with("wOF2"), "{path}");
    }

    let (status, headers, licence) = get(&pool, "/static/fonts/cabin/OFL.txt").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "text/plain; charset=utf-8");
    assert!(licence.contains("SIL Open Font License, Version 1.1"));
    assert!(licence.contains("The Cabin Project Authors"));
}

#[sqlx::test]
async fn stylesheet_font_paths_point_to_served_files(pool: PgPool) {
    let (_, _, tokens) = get(&pool, "/static/css/tokens.css").await;
    for name in ["Cabin-Variable.woff2", "Cabin-Italic-Variable.woff2"] {
        assert!(tokens.contains(&format!("url(\"../fonts/cabin/{name}\")")));
        let (status, _, _) = get(&pool, &format!("/static/fonts/cabin/{name}")).await;
        assert_eq!(status, StatusCode::OK, "{name}");
    }
}

#[sqlx::test]
async fn unknown_paths_are_not_found(pool: PgPool) {
    assert_eq!(get(&pool, "/gibt-es-nicht").await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        get(&pool, "/static/css/missing.css").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&pool, "/static/../Cargo.toml").await.0,
        StatusCode::NOT_FOUND
    );
}

fn without_comments(css: &str) -> String {
    let mut out = String::new();
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = rest[start..]
            .find("*/")
            .map_or("", |end| &rest[start + end + 2..]);
    }
    out.push_str(rest);
    out
}

#[sqlx::test]
async fn logo_is_served_for_both_themes_and_used_as_favicon(pool: PgPool) {
    for theme in ["light", "dark"] {
        let path = format!("/static/icons/logo-{theme}.svg");
        let (status, headers, body) = get(&pool, &path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers[header::CONTENT_TYPE], "image/svg+xml");
        assert!(body.contains("<svg"), "{path}");
        assert!(!body.contains("<script"), "{path}");
    }

    let (_, _, page) = get(&pool, "/").await;
    assert!(page.contains(r#"<link rel="icon" href="/static/icons/logo-light.svg""#));
    assert!(page.contains(
        r#"<link rel="icon" href="/static/icons/logo-dark.svg" type="image/svg+xml" media="(prefers-color-scheme: dark)">"#
    ));
    // Decorative next to the name: no second announcement.
    assert_eq!(page.matches(r#"class="brand-logo "#).count(), 2);
    assert_eq!(page.matches(r#"alt="""#).count(), 2);
}

#[sqlx::test]
async fn every_icon_is_a_served_svg_file(pool: PgPool) {
    let css = get(&pool, "/static/css/base.css").await.2;
    let icons: Vec<&str> = css
        .split(r#"url("/static/icons/"#)
        .skip(1)
        .map(|rest| &rest[..rest.find('"').unwrap()])
        .collect();
    assert!(icons.len() >= 10, "{icons:?}");
    for icon in icons {
        let path = format!("/static/icons/{icon}");
        let (status, headers, body) = get(&pool, &path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers[header::CONTENT_TYPE], "image/svg+xml", "{path}");
        assert!(
            body.starts_with("<svg") && !body.contains("<script"),
            "{path}"
        );
    }

    // Pages link their icons rather than carrying SVG markup.
    for entry in std::fs::read_dir("templates").unwrap() {
        let path = entry.unwrap().path();
        let template = std::fs::read_to_string(&path).unwrap();
        assert!(!template.contains("<svg"), "{}", path.display());
    }
}

#[sqlx::test]
async fn health_endpoints_answer_when_the_database_does(pool: PgPool) {
    for path in ["/healthz", "/readyz"] {
        let (status, _, body) = get(&pool, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(body, "ok");
    }
}

#[sqlx::test]
async fn readiness_fails_without_the_database(pool: PgPool) {
    let app = common::app(pool.clone(), 8080).await;
    pool.close().await;
    let response = app
        .oneshot(
            Request::get("/readyz")
                .header(header::HOST, "localhost:8080")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
}

//! Responses of the web interface, checked without opening a socket.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use steuerwork::web::Origins;
use tower::ServiceExt;

const PORT: u16 = 8080;

async fn send(request: Request<Body>) -> (StatusCode, axum::http::HeaderMap, String) {
    let response = steuerwork::web::router(Origins::loopback(PORT))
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

async fn get(uri: &str) -> (StatusCode, axum::http::HeaderMap, String) {
    send(
        Request::get(uri)
            .header(header::HOST, "127.0.0.1:8080")
            .body(Body::empty())
            .unwrap(),
    )
    .await
}

#[tokio::test]
async fn overview_is_a_german_html_page() {
    let (status, headers, body) = get("/").await;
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

#[tokio::test]
async fn overview_states_preview_limits() {
    let (_, _, body) = get("/").await;
    assert!(body.contains("berechnet noch keine Steuern"));
    assert!(body.contains("übermittelt nichts"));
}

#[tokio::test]
async fn every_page_names_licence_and_source() {
    let (_, _, body) = get("/").await;
    assert!(body.contains("AGPL</abbr>-3.0-only"));
    assert!(body.contains(
        r#"<a href="https://github.com/steuerwork/steuerwork" rel="noopener noreferrer">"#
    ));
}

#[tokio::test]
async fn pages_load_no_resources_from_other_origins() {
    let (_, _, body) = get("/").await;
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

#[tokio::test]
async fn stylesheets_are_served_as_css() {
    for path in ["/static/css/tokens.css", "/static/css/base.css"] {
        let (status, headers, body) = get(path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers[header::CONTENT_TYPE], "text/css; charset=utf-8");
        assert!(body.contains("--sw-"), "{path}");
    }
}

#[tokio::test]
async fn stylesheets_never_uppercase_text() {
    for path in ["/static/css/tokens.css", "/static/css/base.css"] {
        let (_, _, body) = get(path).await;
        assert!(!without_comments(&body).contains("uppercase"), "{path}");
    }
}

#[tokio::test]
async fn cabin_is_served_locally_with_its_licence() {
    for path in [
        "/static/fonts/cabin/Cabin-Variable.woff2",
        "/static/fonts/cabin/Cabin-Italic-Variable.woff2",
    ] {
        let (status, headers, body) = get(path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert_eq!(headers[header::CONTENT_TYPE], "font/woff2");
        assert!(body.starts_with("wOF2"), "{path}");
    }

    let (status, headers, licence) = get("/static/fonts/cabin/OFL.txt").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "text/plain; charset=utf-8");
    assert!(licence.contains("SIL Open Font License, Version 1.1"));
    assert!(licence.contains("The Cabin Project Authors"));
}

#[tokio::test]
async fn stylesheet_font_paths_point_to_served_files() {
    let (_, _, tokens) = get("/static/css/tokens.css").await;
    for name in ["Cabin-Variable.woff2", "Cabin-Italic-Variable.woff2"] {
        assert!(tokens.contains(&format!("url(\"../fonts/cabin/{name}\")")));
        let (status, _, _) = get(&format!("/static/fonts/cabin/{name}")).await;
        assert_eq!(status, StatusCode::OK, "{name}");
    }
}

#[tokio::test]
async fn unknown_paths_are_not_found() {
    assert_eq!(get("/gibt-es-nicht").await.0, StatusCode::NOT_FOUND);
    assert_eq!(
        get("/static/css/missing.css").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(get("/static/../Cargo.toml").await.0, StatusCode::NOT_FOUND);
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

//! Host and origin checks and security headers of the web interface.

mod common;

use axum::body::Body;
use axum::http::{Request, Response, StatusCode, header};
use sqlx::PgPool;
use tower::ServiceExt;

async fn send(pool: &PgPool, request: Request<Body>) -> Response<Body> {
    common::app(pool.clone(), 8080)
        .await
        .oneshot(request)
        .await
        .unwrap()
}

fn get_with_host(host: &str) -> Request<Body> {
    Request::get("/")
        .header(header::HOST, host)
        .body(Body::empty())
        .unwrap()
}

/// A POST to a path that has no handler: passing the checks means 404.
fn post(headers: &[(&str, &str)]) -> Request<Body> {
    let mut request = Request::post("/gibt-es-nicht")
        .header(header::HOST, "localhost:8080")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.body(Body::empty()).unwrap()
}

#[sqlx::test]
async fn answers_to_every_loopback_name(pool: PgPool) {
    for host in [
        "localhost:8080",
        "127.0.0.1:8080",
        "[::1]:8080",
        "LocalHost:8080",
    ] {
        assert_eq!(
            send(&pool, get_with_host(host)).await.status(),
            StatusCode::OK,
            "{host}"
        );
    }
}

#[sqlx::test]
async fn rejects_foreign_hosts(pool: PgPool) {
    // A rebinding attack uses its own name for 127.0.0.1.
    for host in [
        "attacker.example:8080",
        "localhost:9090",
        "localhost",
        "127.0.0.1",
        "localhost.:8080",
    ] {
        assert_eq!(
            send(&pool, get_with_host(host)).await.status(),
            StatusCode::BAD_REQUEST,
            "{host}"
        );
    }
}

#[sqlx::test]
async fn rejects_requests_without_host(pool: PgPool) {
    let request = Request::get("/").body(Body::empty()).unwrap();
    assert_eq!(send(&pool, request).await.status(), StatusCode::BAD_REQUEST);
}

#[sqlx::test]
async fn default_port_may_be_omitted(pool: PgPool) {
    let response = common::app(pool, 80)
        .await
        .oneshot(get_with_host("localhost"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[sqlx::test]
async fn accepts_posts_from_own_pages(pool: PgPool) {
    for headers in [
        &[("sec-fetch-site", "same-origin"), ("origin", "null")][..],
        &[("sec-fetch-site", "same-origin")][..],
        &[("origin", "http://localhost:8080")][..],
        &[("origin", "http://127.0.0.1:8080")][..],
    ] {
        assert_eq!(
            send(&pool, post(headers)).await.status(),
            StatusCode::NOT_FOUND,
            "{headers:?}"
        );
    }
}

#[sqlx::test]
async fn rejects_posts_from_other_sites(pool: PgPool) {
    for headers in [
        &[][..],
        &[("origin", "null")][..],
        &[("origin", "http://attacker.example")][..],
        &[("origin", "https://localhost:8080")][..],
        &[("origin", "http://localhost:9090")][..],
        &[("sec-fetch-site", "cross-site")][..],
        &[("sec-fetch-site", "same-site")][..],
        &[("sec-fetch-site", "none")][..],
        // Sec-Fetch-Site wins over a matching Origin.
        &[
            ("sec-fetch-site", "cross-site"),
            ("origin", "http://localhost:8080"),
        ][..],
    ] {
        assert_eq!(
            send(&pool, post(headers)).await.status(),
            StatusCode::FORBIDDEN,
            "{headers:?}"
        );
    }
}

#[sqlx::test]
async fn sets_security_headers_on_pages_assets_and_rejections(pool: PgPool) {
    let requests = [
        get_with_host("localhost:8080"),
        Request::get("/static/css/base.css")
            .header(header::HOST, "localhost:8080")
            .body(Body::empty())
            .unwrap(),
        get_with_host("attacker.example"),
        post(&[]),
    ];
    for request in requests {
        let uri = request.uri().clone();
        let response = send(&pool, request).await;
        let headers = response.headers();
        let csp = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        for directive in [
            "default-src 'self'",
            "object-src 'none'",
            "base-uri 'none'",
            "form-action 'self'",
            "frame-ancestors 'none'",
        ] {
            assert!(csp.contains(directive), "{uri}: {directive}");
        }
        assert!(!csp.contains("unsafe-inline"), "{uri}");
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff", "{uri}");
        assert_eq!(headers[header::REFERRER_POLICY], "no-referrer", "{uri}");
        assert_eq!(
            headers["cross-origin-opener-policy"], "same-origin",
            "{uri}"
        );
        assert_eq!(
            headers["cross-origin-resource-policy"], "same-origin",
            "{uri}"
        );
        assert!(
            headers["permissions-policy"]
                .to_str()
                .unwrap()
                .contains("camera=()")
        );
        // Plain HTTP on loopback: HSTS would be wrong here.
        assert!(
            !headers.contains_key(header::STRICT_TRANSPORT_SECURITY),
            "{uri}"
        );
    }
}

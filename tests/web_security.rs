//! Host and origin checks and security headers of the web interface.

use axum::body::Body;
use axum::http::{Request, Response, StatusCode, header};
use steuerwork::web::Origins;
use tower::ServiceExt;

async fn send(request: Request<Body>) -> Response<Body> {
    steuerwork::web::router(Origins::loopback(8080))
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
    let mut request = Request::post("/gibt-es-nicht").header(header::HOST, "localhost:8080");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.body(Body::empty()).unwrap()
}

#[tokio::test]
async fn answers_to_every_loopback_name() {
    for host in [
        "localhost:8080",
        "127.0.0.1:8080",
        "[::1]:8080",
        "LocalHost:8080",
    ] {
        assert_eq!(
            send(get_with_host(host)).await.status(),
            StatusCode::OK,
            "{host}"
        );
    }
}

#[tokio::test]
async fn rejects_foreign_hosts() {
    // A rebinding attack uses its own name for 127.0.0.1.
    for host in [
        "attacker.example:8080",
        "localhost:9090",
        "localhost",
        "127.0.0.1",
        "localhost.:8080",
    ] {
        assert_eq!(
            send(get_with_host(host)).await.status(),
            StatusCode::BAD_REQUEST,
            "{host}"
        );
    }
}

#[tokio::test]
async fn rejects_requests_without_host() {
    let request = Request::get("/").body(Body::empty()).unwrap();
    assert_eq!(send(request).await.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn default_port_may_be_omitted() {
    let response = steuerwork::web::router(Origins::loopback(80))
        .oneshot(get_with_host("localhost"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn accepts_posts_from_own_pages() {
    for headers in [
        &[("sec-fetch-site", "same-origin"), ("origin", "null")][..],
        &[("sec-fetch-site", "same-origin")][..],
        &[("origin", "http://localhost:8080")][..],
        &[("origin", "http://127.0.0.1:8080")][..],
    ] {
        assert_eq!(
            send(post(headers)).await.status(),
            StatusCode::NOT_FOUND,
            "{headers:?}"
        );
    }
}

#[tokio::test]
async fn rejects_posts_from_other_sites() {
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
            send(post(headers)).await.status(),
            StatusCode::FORBIDDEN,
            "{headers:?}"
        );
    }
}

#[tokio::test]
async fn sets_security_headers_on_pages_assets_and_rejections() {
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
        let response = send(request).await;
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

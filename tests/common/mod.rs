//! Shared by the web tests.

#![allow(dead_code)]

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderValue, Method, Request, header};
use axum::middleware::{self, Next};
use http_body_util::BodyExt;
use sqlx::PgPool;
use steuerwork::auth::{self, DisplayName, SetupCode, Token, Username};
use steuerwork::persistence::{self, accounts};
use steuerwork::web::{AppState, Origins};

/// The setup code the signed-out app accepts.
pub const SETUP_CODE: &str = "TEST-CODE-0000-0000";

/// The web interface on `port`, backed by a test database, with every
/// request signed in as an owner of the only tenant: a fresh account
/// without a password and a session for it. Like a browser sending a
/// page's form, every POST body starts with the session's form token.
pub async fn app(pool: PgPool, port: u16) -> Router {
    let token = sign_in(&pool).await;
    let cookie = HeaderValue::from_str(&format!("steuerwork_session={}", token.text)).unwrap();
    let csrf = auth::csrf_token(&token.text);
    app_signed_out(pool, port).await.layer(middleware::from_fn(
        move |request: Request<Body>, next: Next| {
            let cookie = cookie.clone();
            let csrf = csrf.clone();
            async move {
                let (mut parts, body) = request.into_parts();
                parts.headers.append(header::COOKIE, cookie);
                let body = if parts.method == Method::POST {
                    let bytes = body.collect().await.unwrap().to_bytes();
                    Body::from(with_form_token(&parts.headers, &csrf, &bytes))
                } else {
                    body
                };
                next.run(Request::from_parts(parts, body)).await
            }
        },
    ))
}

/// `body` with the form token `csrf` as its first field.
pub fn with_form_token(headers: &axum::http::HeaderMap, csrf: &str, body: &[u8]) -> Vec<u8> {
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    let mut out = Vec::new();
    if let Some((_, boundary)) = content_type.split_once("boundary=") {
        out.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"csrf\"\r\n\r\n{csrf}\r\n"
            )
            .as_bytes(),
        );
    } else {
        out.extend_from_slice(format!("csrf={csrf}").as_bytes());
        if !body.is_empty() {
            out.push(b'&');
        }
    }
    out.extend_from_slice(body);
    out
}

/// The web interface on `port` as a browser without a session sees it.
/// The setup accepts [`SETUP_CODE`].
pub async fn app_signed_out(pool: PgPool, port: u16) -> Router {
    let state = AppState::single_tenant(pool)
        .await
        .unwrap()
        .with_setup_code(SetupCode::from_text(SETUP_CODE));
    steuerwork::web::router(Origins::loopback(port), state)
}

/// A new owner account of the only tenant and a session token for it.
pub async fn sign_in(pool: &PgPool) -> Token {
    let tenant = persistence::single_tenant(pool).await.unwrap();
    let token = Token::generate().unwrap();
    // Unique per call: several apps may share one test database.
    let suffix: String = token.hash[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let username = Username::parse(&format!("test-{suffix}")).unwrap();
    let account = accounts::create(
        pool,
        &username,
        &DisplayName::parse("Test").unwrap(),
        None,
        tenant,
        accounts::Role::Owner,
    )
    .await
    .unwrap();
    assert!(
        accounts::start_session(pool, account, &token.hash)
            .await
            .unwrap()
    );
    token
}

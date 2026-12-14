//! Shared by the web tests.

#![allow(dead_code)]

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderValue, Request, header};
use sqlx::PgPool;
use steuerwork::auth::{DisplayName, SetupCode, Token, Username};
use steuerwork::persistence::{self, accounts};
use steuerwork::web::{AppState, Origins};
use tower::util::MapRequestLayer;

/// The setup code the signed-out app accepts.
pub const SETUP_CODE: &str = "TEST-CODE-0000-0000";

/// The web interface on `port`, backed by a test database, with every
/// request signed in as an owner of the only tenant: a fresh account
/// without a password and a session for it.
pub async fn app(pool: PgPool, port: u16) -> Router {
    let token = sign_in(&pool).await;
    let cookie = HeaderValue::from_str(&format!("steuerwork_session={}", token.text)).unwrap();
    app_signed_out(pool, port).await.layer(MapRequestLayer::new(
        move |mut request: Request<Body>| {
            request.headers_mut().append(header::COOKIE, cookie.clone());
            request
        },
    ))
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

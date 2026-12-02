//! Shared by the web tests.

use axum::Router;
use sqlx::PgPool;
use steuerwork::web::{AppState, Origins};

/// The web interface on `port`, backed by a test database.
pub async fn app(pool: PgPool, port: u16) -> Router {
    let state = AppState::single_tenant(pool).await.unwrap();
    steuerwork::web::router(Origins::loopback(port), state)
}

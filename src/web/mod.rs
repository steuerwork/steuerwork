//! The web interface: server-rendered German pages and their assets.

mod assets;
mod cases;
mod security;
mod theme;

pub use security::Origins;

use std::net::SocketAddr;

use askama::Template;
use axum::http::{StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Router, middleware};
use sqlx::PgPool;
use tokio::net::TcpListener;

use crate::persistence::{self, SingleTenantError, TenantId};
use theme::Theme;

/// What request handlers share: the database and whose data they serve.
#[derive(Clone)]
pub struct AppState {
    pool: PgPool,
    /// Until accounts exist, every request acts for the only tenant.
    tenant: TenantId,
}

impl AppState {
    /// State for an instance in single-tenant mode.
    pub async fn single_tenant(pool: PgPool) -> Result<Self, SingleTenantError> {
        let tenant = persistence::single_tenant(&pool).await?;
        Ok(Self { pool, tenant })
    }
}

/// Why the server refuses a listen address.
#[derive(Debug, PartialEq, Eq)]
pub enum ListenError {
    /// The text is not an `IP:port` socket address.
    Invalid,
    /// The address is reachable from other machines. Without accounts and
    /// TLS nothing protects the data there, so only loopback is allowed.
    NotLoopback,
}

/// The address the server listens on when none is given.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:8080";

/// Parses a listen address and accepts only loopback addresses.
pub fn listen_address(text: &str) -> Result<SocketAddr, ListenError> {
    let addr: SocketAddr = text.parse().map_err(|_| ListenError::Invalid)?;
    if addr.ip().is_loopback() {
        Ok(addr)
    } else {
        Err(ListenError::NotLoopback)
    }
}

/// Serves the web interface on an already bound listener until Ctrl+C.
pub async fn serve(listener: TcpListener, state: AppState) -> std::io::Result<()> {
    let origins = Origins::loopback(listener.local_addr()?.port());
    axum::serve(listener, router(origins, state))
        .with_graceful_shutdown(async {
            // If the signal handler cannot be installed, run until killed.
            if tokio::signal::ctrl_c().await.is_err() {
                std::future::pending::<()>().await;
            }
        })
        .await
}

/// All routes of the web interface, answering only to `origins`.
pub fn router(origins: Origins, state: AppState) -> Router {
    Router::new()
        .route("/", get(cases::overview))
        .route("/cases", post(cases::create))
        .route("/theme", post(theme::choose))
        .route("/static/{*path}", get(assets::serve))
        .fallback(not_found)
        .with_state(state)
        // The last layer added runs first: rejections get headers too.
        .layer(middleware::from_fn_with_state(
            origins,
            security::check_request,
        ))
        .layer(middleware::from_fn(security::set_headers))
}

/// What the page shell around every page needs to know.
struct Shell {
    nav: Nav,
    theme: Theme,
    /// Path of the current page, where the theme form returns to.
    path: String,
    version: &'static str,
    source_url: &'static str,
}

impl Shell {
    fn new(nav: Nav, theme: Theme, uri: &Uri) -> Self {
        Self {
            nav,
            theme,
            path: uri.path().to_owned(),
            version: crate::VERSION,
            source_url: crate::SOURCE_URL,
        }
    }
}

/// The entry of the main navigation that the current page belongs to.
#[derive(PartialEq, Eq)]
enum Nav {
    Overview,
}

async fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "Seite nicht gefunden.").into_response()
}

fn render(page: &impl Template) -> Response {
    render_with_status(StatusCode::OK, page)
}

fn render_with_status(status: StatusCode, page: &impl Template) -> Response {
    match page.render() {
        Ok(html) => (status, Html(html)).into_response(),
        Err(_) => internal_error(),
    }
}

/// Answers a failed database call without revealing its details.
///
/// Only the message is logged. PostgreSQL puts row values into an
/// error's detail, which the message leaves out.
fn database_error(err: &sqlx::Error) -> Response {
    eprintln!("Datenbankfehler: {err}");
    internal_error()
}

fn internal_error() -> Response {
    (StatusCode::INTERNAL_SERVER_ERROR, "Interner Fehler.").into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_loopback_addresses() {
        assert!(listen_address("127.0.0.1:8080").is_ok());
        assert!(listen_address("[::1]:8080").is_ok());
        assert!(listen_address(DEFAULT_LISTEN).is_ok());
    }

    #[test]
    fn refuses_addresses_reachable_from_the_network() {
        assert_eq!(
            listen_address("0.0.0.0:8080"),
            Err(ListenError::NotLoopback)
        );
        assert_eq!(listen_address("[::]:8080"), Err(ListenError::NotLoopback));
        assert_eq!(
            listen_address("192.168.1.10:8080"),
            Err(ListenError::NotLoopback)
        );
    }

    #[test]
    fn refuses_text_that_is_not_an_address() {
        assert_eq!(listen_address("localhost:8080"), Err(ListenError::Invalid));
        assert_eq!(listen_address("127.0.0.1"), Err(ListenError::Invalid));
    }
}

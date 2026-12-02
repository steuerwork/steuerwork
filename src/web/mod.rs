//! The web interface: server-rendered German pages and their assets.

mod assets;
mod security;

pub use security::Origins;

use std::net::SocketAddr;

use askama::Template;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Router, middleware};
use tokio::net::TcpListener;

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
pub async fn serve(listener: TcpListener) -> std::io::Result<()> {
    let origins = Origins::loopback(listener.local_addr()?.port());
    axum::serve(listener, router(origins))
        .with_graceful_shutdown(async {
            // If the signal handler cannot be installed, run until killed.
            if tokio::signal::ctrl_c().await.is_err() {
                std::future::pending::<()>().await;
            }
        })
        .await
}

/// All routes of the web interface, answering only to `origins`.
pub fn router(origins: Origins) -> Router {
    Router::new()
        .route("/", get(overview))
        .route("/static/{*path}", get(assets::serve))
        .fallback(not_found)
        // The last layer added runs first: rejections get headers too.
        .layer(middleware::from_fn_with_state(
            origins,
            security::check_request,
        ))
        .layer(middleware::from_fn(security::set_headers))
}

/// Facts about the program shown in every page footer.
struct About {
    version: &'static str,
    source_url: &'static str,
}

const ABOUT: About = About {
    version: crate::VERSION,
    source_url: crate::SOURCE_URL,
};

/// The entry of the main navigation that the current page belongs to.
#[derive(PartialEq, Eq)]
enum Nav {
    Overview,
}

#[derive(Template)]
#[template(path = "overview.html")]
struct Overview {
    about: About,
    nav: Nav,
}

async fn overview() -> Response {
    render(&Overview {
        about: ABOUT,
        nav: Nav::Overview,
    })
}

async fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "Seite nicht gefunden.").into_response()
}

fn render(page: &impl Template) -> Response {
    match page.render() {
        Ok(html) => Html(html).into_response(),
        Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, "Interner Fehler.").into_response(),
    }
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

//! Browser-facing protection that applies to every request.
//!
//! Loopback is not a security boundary for browsers: any website can make
//! the user's browser send requests to `127.0.0.1`, and DNS rebinding lets
//! a foreign host name resolve to it. So the server answers only requests
//! addressed to one of its own names, accepts state-changing requests only
//! from its own pages, and sets headers that stop framing, sniffing and
//! loading anything from elsewhere.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// The names under which this instance may be addressed.
#[derive(Clone)]
pub struct Origins {
    /// Accepted `Host` header values, such as `localhost:8080`.
    hosts: Arc<[String]>,
}

impl Origins {
    /// The loopback names for a port: `localhost`, `127.0.0.1` and `[::1]`.
    pub fn loopback(port: u16) -> Self {
        let names = ["localhost", "127.0.0.1", "[::1]"];
        let mut hosts: Vec<String> = names.iter().map(|name| format!("{name}:{port}")).collect();
        // Browsers leave out the default port.
        if port == 80 {
            hosts.extend(names.iter().map(|name| (*name).to_owned()));
        }
        Self {
            hosts: hosts.into(),
        }
    }

    fn has_host(&self, host: &str) -> bool {
        self.hosts
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(host))
    }

    fn has_origin(&self, origin: &str) -> bool {
        origin
            .strip_prefix("http://")
            .is_some_and(|host| self.has_host(host))
    }
}

/// Rejects requests for a foreign host and cross-site state changes.
pub async fn check_request(
    State(origins): State<Origins>,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok());
    if !host.is_some_and(|host| origins.has_host(host)) {
        return (StatusCode::BAD_REQUEST, "Unbekannter Host.").into_response();
    }
    if !is_safe(request.method()) && !is_same_origin(&origins, headers) {
        return (
            StatusCode::FORBIDDEN,
            "Anfrage von fremder Seite abgelehnt.",
        )
            .into_response();
    }
    next.run(request).await
}

pub(super) fn is_safe(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// Whether a state-changing request comes from one of this instance's pages.
///
/// `Sec-Fetch-Site` is decisive when the browser sends it. Because pages
/// use `Referrer-Policy: no-referrer`, browsers send `Origin: null` with
/// their own form posts, so `Origin` only helps browsers without
/// `Sec-Fetch-Site`. A request with neither header is refused.
fn is_same_origin(origins: &Origins, headers: &HeaderMap) -> bool {
    if let Some(site) = headers.get("sec-fetch-site") {
        return site == "same-origin";
    }
    headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|origin| origins.has_origin(origin))
}

/// Content Security Policy: everything from this origin, nothing inline.
const CSP: &str = "default-src 'self'; object-src 'none'; base-uri 'none'; \
                   form-action 'self'; frame-ancestors 'none'";

/// Browser features no page uses.
const PERMISSIONS: &str = "accelerometer=(), autoplay=(), camera=(), display-capture=(), \
                           geolocation=(), gyroscope=(), magnetometer=(), microphone=(), \
                           midi=(), payment=(), publickey-credentials-get=(), \
                           screen-wake-lock=(), serial=(), usb=(), xr-spatial-tracking=()";

/// Adds the security headers to every response.
pub async fn set_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, CSP),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (
            header::HeaderName::from_static("cross-origin-opener-policy"),
            "same-origin",
        ),
        (
            header::HeaderName::from_static("cross-origin-resource-policy"),
            "same-origin",
        ),
        (
            header::HeaderName::from_static("permissions-policy"),
            PERMISSIONS,
        ),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

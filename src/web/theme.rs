//! The colour theme: follow the system, or always light or dark.
//!
//! The choice lives in a cookie that holds nothing else, so it works before
//! login and without JavaScript: a form posts the choice, the server sets
//! the cookie and renders `data-theme` on `<html>` from then on. Pages
//! therefore never flash in the wrong theme and need no inline script.

use std::convert::Infallible;

use axum::Form;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

const COOKIE: &str = "theme";

/// One year. The cookie carries only this preference.
const MAX_AGE_SECONDS: u32 = 365 * 24 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Theme {
    System,
    Light,
    Dark,
}

impl Theme {
    pub(super) const ALL: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];

    /// The value used in the cookie and in the form.
    pub(super) fn value(self) -> &'static str {
        match self {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }

    fn from_value(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|theme| theme.value() == value)
    }

    /// The value of `data-theme` on `<html>`; none means follow the system.
    pub(super) fn attribute(self) -> Option<&'static str> {
        match self {
            Theme::System => None,
            Theme::Light => Some("light"),
            Theme::Dark => Some("dark"),
        }
    }

    /// The `<meta name="color-scheme">` content: which schemes the page
    /// may be shown in, so the browser paints its canvas and native
    /// controls right from the start.
    pub(super) fn color_scheme(self) -> &'static str {
        match self {
            Theme::System => "light dark",
            Theme::Light => "light",
            Theme::Dark => "dark",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Theme::System => "System",
            Theme::Light => "Hell",
            Theme::Dark => "Dunkel",
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Theme {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Infallible> {
        Ok(Theme::from_cookie(&parts.headers))
    }
}

impl Theme {
    /// The theme the request's cookie names, or the system's.
    pub(super) fn from_cookie(headers: &axum::http::HeaderMap) -> Self {
        let theme = headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(';'))
            .filter_map(|pair| pair.trim().split_once('='))
            .find(|(name, _)| *name == COOKIE)
            .and_then(|(_, value)| Theme::from_value(value));
        theme.unwrap_or(Theme::System)
    }
}

#[derive(Deserialize)]
pub(super) struct Choice {
    theme: String,
    back: Option<String>,
}

/// Stores the chosen theme and returns to the page the form was on.
pub(super) async fn choose(Form(choice): Form<Choice>) -> Response {
    let Some(theme) = Theme::from_value(&choice.theme) else {
        return (StatusCode::BAD_REQUEST, "Unbekannte Darstellung.").into_response();
    };
    let cookie = format!(
        "{COOKIE}={}; Path=/; Max-Age={MAX_AGE_SECONDS}; SameSite=Lax; HttpOnly",
        theme.value()
    );
    let target = choice
        .back
        .as_deref()
        .filter(|path| is_local_path(path))
        .unwrap_or("/");
    let mut response = Redirect::to(target).into_response();
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}

/// Whether a return path stays on this site. Anything else could turn the
/// form into an open redirect.
pub(super) fn is_local_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && path.len() <= 512
        && path.chars().all(|c| c.is_ascii_graphic() && c != '\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_round_trip() {
        for theme in Theme::ALL {
            assert_eq!(Theme::from_value(theme.value()), Some(theme));
        }
        assert_eq!(Theme::from_value("Dark"), None);
    }

    #[test]
    fn only_local_paths_are_return_targets() {
        assert!(is_local_path("/"));
        assert!(is_local_path("/help/eur?section=2"));
        for path in [
            "",
            "https://attacker.example/",
            "//attacker.example/",
            "/\\attacker.example/",
            "/a b",
            "/\r\nSet-Cookie: x=y",
            "attacker",
        ] {
            assert!(!is_local_path(path), "{path:?}");
        }
    }
}

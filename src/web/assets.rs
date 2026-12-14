//! Static files compiled into the binary.
//!
//! Every resource a page needs is served from the application origin, so an
//! instance works without internet access and the CSP can stay `'self'`.

use axum::extract::Path;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

struct Asset {
    path: &'static str,
    content_type: &'static str,
    body: &'static [u8],
}

const CSS: &str = "text/css; charset=utf-8";
const TEXT: &str = "text/plain; charset=utf-8";
const WOFF2: &str = "font/woff2";
const SVG: &str = "image/svg+xml";
const JS: &str = "text/javascript; charset=utf-8";

/// Icons, each an SVG file drawn through a CSS mask (see base.css).
macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        &[$(Asset {
            path: concat!("icons/", $name, ".svg"),
            content_type: SVG,
            body: include_bytes!(concat!("../../static/icons/", $name, ".svg")),
        }),*]
    };
}

const ICONS: &[Asset] = icons![
    "calendar",
    "download",
    "help",
    "history",
    "keyboard",
    "print",
    "redo",
    "row-insert",
    "row-remove",
    "status-danger",
    "status-neutral",
    "status-success",
    "status-warning",
    "theme-dark",
    "theme-dark-chosen",
    "theme-light",
    "theme-light-chosen",
    "theme-system",
    "theme-system-chosen",
    "undo",
];

const ASSETS: &[Asset] = &[
    Asset {
        path: "css/tokens.css",
        content_type: CSS,
        body: include_bytes!("../../static/css/tokens.css"),
    },
    Asset {
        path: "css/base.css",
        content_type: CSS,
        body: include_bytes!("../../static/css/base.css"),
    },
    // Compiled from ui/src by `npm run build` in ui/; see ui/package.json.
    Asset {
        path: "js/submit-once.js",
        content_type: JS,
        body: include_bytes!("../../static/js/submit-once.js"),
    },
    Asset {
        path: "js/entry-table.js",
        content_type: JS,
        body: include_bytes!("../../static/js/entry-table.js"),
    },
    Asset {
        path: "js/print-button.js",
        content_type: JS,
        body: include_bytes!("../../static/js/print-button.js"),
    },
    Asset {
        path: "js/password-reveal.js",
        content_type: JS,
        body: include_bytes!("../../static/js/password-reveal.js"),
    },
    // The logo, in the primary colour of each theme. Also the favicon.
    Asset {
        path: "icons/logo-light.svg",
        content_type: SVG,
        body: include_bytes!("../../static/icons/logo-light.svg"),
    },
    Asset {
        path: "icons/logo-dark.svg",
        content_type: SVG,
        body: include_bytes!("../../static/icons/logo-dark.svg"),
    },
    // Cabin, converted from google/fonts; see docs/upstream.md. The OFL
    // requires the licence to travel with the font.
    Asset {
        path: "fonts/cabin/Cabin-Variable.woff2",
        content_type: WOFF2,
        body: include_bytes!("../../static/fonts/cabin/Cabin-Variable.woff2"),
    },
    Asset {
        path: "fonts/cabin/Cabin-Italic-Variable.woff2",
        content_type: WOFF2,
        body: include_bytes!("../../static/fonts/cabin/Cabin-Italic-Variable.woff2"),
    },
    Asset {
        path: "fonts/cabin/OFL.txt",
        content_type: TEXT,
        body: include_bytes!("../../static/fonts/cabin/OFL.txt"),
    },
    Asset {
        path: "fonts/cabin/FONTLOG.txt",
        content_type: TEXT,
        body: include_bytes!("../../static/fonts/cabin/FONTLOG.txt"),
    },
];

pub(super) async fn serve(Path(path): Path<String>) -> Response {
    match ASSETS.iter().chain(ICONS).find(|asset| asset.path == path) {
        Some(asset) => (
            [
                (header::CONTENT_TYPE, asset.content_type),
                // Names carry no content hash yet, so revalidate every time.
                (header::CACHE_CONTROL, "no-cache"),
            ],
            asset.body,
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "Datei nicht gefunden.").into_response(),
    }
}

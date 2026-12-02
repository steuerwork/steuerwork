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
];

pub(super) async fn serve(Path(path): Path<String>) -> Response {
    match ASSETS.iter().find(|asset| asset.path == path) {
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

//! The form token every form of a session sends first.
//!
//! Each form that changes something carries a hidden `csrf` field as its
//! first field, so the check reads only the start of the body: up to
//! [`PREFIX_LIMIT`] bytes, which it hands on to the handler together with
//! the rest, unchanged. Large uploads are neither buffered nor limited
//! here; their handlers keep their own limits and messages. Browsers send
//! fields in the order of the page, for URL-encoded and multipart forms
//! alike.

use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes, HttpBody};
use axum::http::{HeaderMap, header};
use http_body::{Frame, SizeHint};
use http_body_util::BodyExt;

/// How much of a body is read to find the token. The field and its
/// multipart headers take far less.
const PREFIX_LIMIT: usize = 4096;

/// Reads the start of `body`, returns the form token in its first field
/// if there is one, and a body that yields everything it would have.
pub(super) async fn first_field(headers: &HeaderMap, body: Body) -> (Option<String>, Body) {
    let mut body = body;
    let mut prefix = Vec::new();
    let mut trailing = None;
    while prefix.len() < PREFIX_LIMIT {
        match body.frame().await {
            Some(Ok(frame)) => match frame.into_data() {
                Ok(data) => prefix.extend_from_slice(&data),
                Err(frame) => {
                    trailing = Some(frame);
                    break;
                }
            },
            // The handler meets the same error when it reads on.
            Some(Err(_)) | None => break,
        }
    }
    let token = token_in(headers, &prefix);
    let rest = Prefixed {
        prefix: Some(Bytes::from(prefix)),
        trailing,
        rest: body,
    };
    (token, Body::new(rest))
}

/// The value of the first field of a URL-encoded or multipart body that
/// starts with `prefix`, if that field is the token.
fn token_in(headers: &HeaderMap, prefix: &[u8]) -> Option<String> {
    let content_type = headers.get(header::CONTENT_TYPE)?.to_str().ok()?;
    let media = content_type.split(';').next()?.trim();
    let text = std::str::from_utf8(prefix)
        .or_else(|err| std::str::from_utf8(&prefix[..err.valid_up_to()]))
        .ok()?;
    if media.eq_ignore_ascii_case("application/x-www-form-urlencoded") {
        let value = text.strip_prefix("csrf=")?;
        let end = value.find('&').unwrap_or(value.len());
        // A token is URL-safe base64, which needs no percent-encoding.
        Some(value[..end].to_owned())
    } else if media.eq_ignore_ascii_case("multipart/form-data") {
        let boundary = content_type
            .split(';')
            .filter_map(|param| param.trim().split_once('='))
            .find(|(name, _)| name.eq_ignore_ascii_case("boundary"))
            .map(|(_, value)| value.trim_matches('"'))?;
        let part = text.strip_prefix(&format!("--{boundary}\r\n"))?;
        let (head, rest) = part.split_once("\r\n\r\n")?;
        let names_token = head.lines().any(|line| {
            line.to_ascii_lowercase()
                .starts_with("content-disposition:")
                && line.contains("name=\"csrf\"")
        });
        if !names_token {
            return None;
        }
        let end = rest.find(&format!("\r\n--{boundary}"))?;
        Some(rest[..end].to_owned())
    } else {
        None
    }
}

/// A body that yields `prefix` first, then the frame that stopped the
/// reading, then the rest of the original body.
struct Prefixed {
    prefix: Option<Bytes>,
    trailing: Option<Frame<Bytes>>,
    rest: Body,
}

impl HttpBody for Prefixed {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        if let Some(prefix) = self.prefix.take()
            && !prefix.is_empty()
        {
            return Poll::Ready(Some(Ok(Frame::data(prefix))));
        }
        if let Some(frame) = self.trailing.take() {
            return Poll::Ready(Some(Ok(frame)));
        }
        Pin::new(&mut self.rest).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.prefix.as_ref().is_none_or(Bytes::is_empty)
            && self.trailing.is_none()
            && self.rest.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        let known = self.prefix.as_ref().map_or(0, Bytes::len) as u64;
        let rest = self.rest.size_hint();
        let mut hint = SizeHint::new();
        hint.set_lower(rest.lower() + known);
        if let Some(upper) = rest.upper() {
            hint.set_upper(upper + known);
        }
        hint
    }
}

#[cfg(test)]
mod tests {
    use axum::http::HeaderValue;

    use super::*;

    fn headers(content_type: &'static str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
        headers
    }

    async fn read(content_type: &'static str, body: Vec<u8>) -> (Option<String>, Vec<u8>) {
        let (token, body) = first_field(&headers(content_type), Body::from(body)).await;
        let bytes = body.collect().await.unwrap().to_bytes();
        (token, bytes.to_vec())
    }

    #[tokio::test]
    async fn finds_the_token_first_in_a_url_encoded_form() {
        let body = b"csrf=abc-_9&label=X&year=2026".to_vec();
        let (token, rest) = read("application/x-www-form-urlencoded", body.clone()).await;
        assert_eq!(token.as_deref(), Some("abc-_9"));
        assert_eq!(rest, body, "the handler gets the whole body");
        let (token, _) = read(
            "application/x-www-form-urlencoded",
            b"label=X&csrf=abc".to_vec(),
        )
        .await;
        assert_eq!(token, None, "only the first field counts");
    }

    #[tokio::test]
    async fn finds_the_token_first_in_a_multipart_form_and_keeps_a_large_rest() {
        let mut body = b"--XyZ\r\nContent-Disposition: form-data; name=\"csrf\"\r\n\r\ntok_1\r\n--XyZ\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.csv\"\r\n\r\n".to_vec();
        body.extend(std::iter::repeat_n(b'x', 3 * PREFIX_LIMIT));
        body.extend_from_slice(b"\r\n--XyZ--\r\n");
        let (token, rest) = read("multipart/form-data; boundary=XyZ", body.clone()).await;
        assert_eq!(token.as_deref(), Some("tok_1"));
        assert_eq!(rest, body);
    }

    #[tokio::test]
    async fn anything_else_has_no_token() {
        for (content_type, body) in [
            (
                "multipart/form-data; boundary=XyZ",
                &b"--XyZ\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\ncsrf\r\n--XyZ--"[..],
            ),
            ("text/plain", b"csrf=abc"),
            ("application/x-www-form-urlencoded", b""),
        ] {
            assert_eq!(
                read(content_type, body.to_vec()).await.0,
                None,
                "{content_type}"
            );
        }
    }
}

#[cfg(test)]
mod template_tests {
    /// Every form that posts carries the token first, except signing in,
    /// which has no session yet. A form without it would always fail.
    #[test]
    fn every_posting_form_starts_with_the_token() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/templates");
        let mut forms = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if matches!(name.as_str(), "login.html" | "setup.html") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for (start, _) in text.match_indices("<form") {
                let tag_end = start + text[start..].find('>').unwrap() + 1;
                if !text[start..tag_end].contains(r#"method="post""#) {
                    continue;
                }
                forms += 1;
                assert!(
                    text[tag_end..]
                        .trim_start()
                        .starts_with(r#"{% include "csrf_field.html" %}"#),
                    "{name}: a form without the token first"
                );
            }
        }
        assert!(forms >= 8, "{forms}");
    }
}

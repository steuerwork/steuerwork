//! The component guide, which shows every entry of docs/ui-components.md.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;

const CATALOGUE: &str = include_str!("../docs/ui-components.md");

async fn guide(pool: &PgPool) -> (StatusCode, String) {
    let request = Request::get("/dev/components")
        .header(header::HOST, "127.0.0.1:8080")
        .body(Body::empty())
        .unwrap();
    let response = common::app(pool.clone(), 8080)
        .await
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

/// The anchor GitHub gives a Markdown heading.
fn anchor(heading: &str) -> String {
    heading
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-')
        .map(|c| if c == ' ' { '-' } else { c })
        .collect()
}

/// The anchors of the catalogue's entries for components that exist: those
/// whose status is Partial, Pattern or Page-specific, not Planned.
fn built_components() -> Vec<String> {
    let lines: Vec<&str> = CATALOGUE.lines().collect();
    lines
        .iter()
        .enumerate()
        .filter_map(|(at, line)| {
            let heading = line.strip_prefix("### ")?;
            let status = lines[at + 1..].iter().find(|line| !line.is_empty())?;
            ["**Partial**", "**Pattern**", "**Page-specific**"]
                .iter()
                .any(|built| status.starts_with(built))
                .then(|| anchor(heading))
        })
        .collect()
}

/// The icon classes of the catalogue's inventory.
fn inventory_icons() -> Vec<&'static str> {
    let inventory = CATALOGUE
        .split("### Inventory")
        .nth(1)
        .unwrap()
        .split("\n### ")
        .next()
        .unwrap();
    inventory
        .lines()
        .filter_map(|row| row.split('|').nth(3))
        .filter_map(|cell| cell.trim().strip_prefix("`icon-"))
        .filter_map(|cell| cell.strip_suffix('`'))
        .collect()
}

#[test]
fn the_catalogue_is_read_as_expected() {
    let components = built_components();
    assert!(components.len() > 40, "{components:?}");
    assert!(components.contains(&"quiet-action-link".to_owned()));
    assert!(components.contains(&"editable-table".to_owned()));
    assert!(!components.contains(&"which-message".to_owned()));
    assert!(!components.contains(&"inventory".to_owned()));

    let icons = inventory_icons();
    assert_eq!(icons.len(), 17, "{icons:?}");
    assert!(icons.contains(&"theme-dark"));
}

#[cfg(debug_assertions)]
#[sqlx::test]
async fn the_guide_shows_every_component_of_the_catalogue(pool: PgPool) {
    let (status, page) = guide(&pool).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("<h1>Komponenten</h1>"));

    for component in built_components() {
        assert!(
            page.contains(&format!(r#"id="{component}""#)),
            "no specimen for {component}"
        );
    }
    for icon in inventory_icons() {
        assert!(
            page.contains(&format!(r#"class="icon icon-{icon}""#)),
            "no specimen for the icon {icon}"
        );
    }
}

#[cfg(debug_assertions)]
#[sqlx::test]
async fn the_guide_uses_shared_templates_and_writes_nothing(pool: PgPool) {
    let (_, page) = guide(&pool).await;
    // The value list and the select field come from their partials, with
    // values formatted by the application.
    assert!(page.contains(r#"<dl class="entry-values">"#));
    assert!(page.contains("1.200,00\u{a0}€"));
    assert!(page.contains(r#"<select id="example-delimiter" name="example-delimiter""#));
    // The only forms are the theme switch and the logout in the header.
    assert_eq!(page.matches("<form").count(), 2);
    assert!(page.contains(r#"<form method="post" action="/logout">"#));
    assert!(!page.contains("/cases/"));
    // No two elements share an id.
    let mut ids: Vec<&str> = page
        .split(r#" id=""#)
        .skip(1)
        .map(|rest| &rest[..rest.find('"').unwrap()])
        .collect();
    ids.sort_unstable();
    let count = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), count, "duplicate ids");
}

#[cfg(not(debug_assertions))]
#[sqlx::test]
async fn release_builds_have_no_guide(pool: PgPool) {
    assert_eq!(guide(&pool).await.0, StatusCode::NOT_FOUND);
}

//! „Steuerwissen“, the help articles, through the web interface.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::PgPool;
use steuerwork::domain::case::CaseLabel;
use steuerwork::domain::period::TaxYear;
use steuerwork::persistence::{self, cases};
use tower::ServiceExt;

async fn get(pool: &PgPool, path: &str) -> (StatusCode, String) {
    let request = Request::get(path)
        .header(header::HOST, "localhost:8080")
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

#[sqlx::test]
async fn every_page_links_the_knowledge_section(pool: PgPool) {
    let (_, body) = get(&pool, "/").await;
    assert!(body.contains(r#"<li><a href="/knowledge">Steuerwissen</a></li>"#));
}

#[sqlx::test]
async fn the_index_lists_the_articles(pool: PgPool) {
    let (status, body) = get(&pool, "/knowledge").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<h1>Steuerwissen</h1>"));
    assert!(body.contains(r#"<a href="/knowledge" aria-current="page">Steuerwissen</a>"#));
    assert!(body.contains(
        r#"<h2><a href="/knowledge/eur-gewinn">Gewinn in der Einnahmenüberschussrechnung</a></h2>"#
    ));
    assert!(body.contains("Steuerjahr 2026"));
    assert!(body.contains("Noch nicht fachlich geprüft"));
    // A top-level page has no back link.
    assert!(!body.contains("back-link"));
}

#[sqlx::test]
async fn an_article_shows_its_text_scope_and_sources(pool: PgPool) {
    let (status, body) = get(&pool, "/knowledge/eur-gewinn").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<title>Gewinn in der Einnahmenüberschussrechnung – SteuerWork</title>"));
    assert!(
        body.contains(r#"<h1 id="article-title">Gewinn in der Einnahmenüberschussrechnung</h1>"#)
    );
    assert_eq!(body.matches("<h1").count(), 1);
    assert!(body.contains(r#"<h2 id="wann-nicht">Wann nicht</h2>"#));
    assert!(body.contains(r#"<span class="article-period">Steuerjahr 2026</span>"#));
    assert!(body.contains("Noch nicht fachlich geprüft"));
    // The example as a table with a row header and right-aligned amounts.
    assert!(body.contains(r#"<td class="numeric amount">30.000,00 €</td>"#));
    // Sources leave the site marked as such.
    assert!(body.contains(
        r#"<a href="https://www.gesetze-im-internet.de/estg/__4.html" rel="noopener noreferrer">§ 4 Abs. 3 Satz 1 EStG</a> <span class="muted">(Gesetze im Internet, externer Link)</span>"#
    ));
    assert!(body.contains(r#"<a class="back-link" href="/knowledge">Zurück zu Steuerwissen</a>"#));
}

#[sqlx::test]
async fn unknown_articles_are_not_found(pool: PgPool) {
    for path in [
        "/knowledge/unbekannt",
        "/knowledge/README",
        "/knowledge/eur-gewinn.md",
    ] {
        let (status, _) = get(&pool, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
}

async fn new_case(pool: &PgPool) -> String {
    let tenant = persistence::single_tenant(pool).await.unwrap();
    let label = CaseLabel::parse("Beispielfall").unwrap();
    cases::create(pool, tenant, &label, TaxYear::new(2026).unwrap())
        .await
        .unwrap()
        .to_string()
}

#[sqlx::test]
async fn opened_from_a_case_the_article_keeps_its_context_and_way_back(pool: PgPool) {
    let case = new_case(&pool).await;
    let (_, body) = get(
        &pool,
        &format!("/knowledge/eur-gewinn?back=%2Fcases%2F{case}%2Finterview%2Fmixed-use"),
    )
    .await;
    assert!(body.contains(&format!(
        r#"<a class="back-link" href="/cases/{case}/interview/mixed-use">Zurück zur Frage</a>"#
    )));
    assert!(body.contains("Steuerfall: <strong>Beispielfall</strong>"));
    assert!(body.contains(&format!(
        r#"<a href="/cases/{case}/calculation">Berechnung</a>"#
    )));
    assert!(body.contains(r#"<a href="/knowledge" aria-current="page">Steuerwissen</a>"#));
    // The theme switch returns to the article with its way back.
    assert!(body.contains(&format!(
        r#"<input type="hidden" name="back" value="/knowledge/eur-gewinn?back=%2Fcases%2F{case}%2Finterview%2Fmixed-use">"#
    )));
}

#[sqlx::test]
async fn the_back_link_returns_only_to_a_case_of_the_tenant(pool: PgPool) {
    let unknown = "0193f1c2-7a4b-7c3d-8e5f-0123456789ab";
    for back in [
        format!("%2Fcases%2F{unknown}%2Fcalculation"),
        "https%3A%2F%2Fexample.org%2F".to_owned(),
    ] {
        let (status, body) = get(&pool, &format!("/knowledge/eur-gewinn?back={back}")).await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            body.contains(r#"<a class="back-link" href="/knowledge">Zurück zu Steuerwissen</a>"#)
        );
        assert!(!body.contains("example.org"));
        assert!(!body.contains(unknown));
        assert!(!body.contains("Steuerfall:"));
    }
}

#[sqlx::test]
async fn questions_link_the_section_that_explains_them(pool: PgPool) {
    let case = new_case(&pool).await;
    let (_, body) = get(&pool, &format!("/cases/{case}/interview/mixed-use")).await;
    assert!(body.contains(&format!(
        r#"<a href="/knowledge/eur-gewinn?back=%2Fcases%2F{case}%2Finterview%2Fmixed-use#wann-nicht">Mehr dazu im Steuerwissen: Gewinn in der Einnahmenüberschussrechnung</a>"#
    )));
    // A question the article doesn't explain links nothing.
    let (_, body) = get(&pool, &format!("/cases/{case}/interview/loans")).await;
    assert!(!body.contains("/knowledge/eur-gewinn"));
}

//! Several tenants on one instance: each session sees only the tenant it
//! works in, roles limit what it may change, and switching needs a
//! membership.

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::PgPool;
use steuerwork::auth::{self, DisplayName, Token, Username};
use steuerwork::domain::case::CaseLabel;
use steuerwork::domain::period::TaxYear;
use steuerwork::persistence::accounts::{self, AccountId, Role};
use steuerwork::persistence::{self, TenantId, cases};
use tower::ServiceExt;

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

async fn send(app: &Router, request: Request<Body>) -> Reply {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    Reply {
        status,
        headers,
        body: String::from_utf8(bytes.to_vec()).unwrap(),
    }
}

fn get(path: &str, session: &Token) -> Request<Body> {
    Request::get(path)
        .header(header::HOST, "localhost:8080")
        .header(
            header::COOKIE,
            format!("steuerwork_session={}", session.text),
        )
        .body(Body::empty())
        .unwrap()
}

/// A form post as a page of `session` sends it, token first.
fn post(path: &str, form: &str, session: &Token) -> Request<Body> {
    let body = format!("csrf={}&{form}", auth::csrf_token(&session.text));
    Request::post(path)
        .header(header::HOST, "localhost:8080")
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(
            header::COOKIE,
            format!("steuerwork_session={}", session.text),
        )
        .body(Body::from(body))
        .unwrap()
}

async fn account(pool: &PgPool, name: &str, tenant: TenantId, role: Role) -> AccountId {
    accounts::create(
        pool,
        &Username::parse(name).unwrap(),
        &DisplayName::parse(name).unwrap(),
        None,
        tenant,
        role,
    )
    .await
    .unwrap()
}

async fn session(pool: &PgPool, account: AccountId) -> Token {
    let token = Token::generate().unwrap();
    assert!(
        accounts::start_session(pool, account, &token.hash)
            .await
            .unwrap()
    );
    token
}

async fn case(pool: &PgPool, tenant: TenantId, label: &str) -> String {
    let id = cases::create(
        pool,
        tenant,
        &CaseLabel::parse(label).unwrap(),
        TaxYear::new(2026).unwrap(),
    )
    .await
    .unwrap();
    format!("/cases/{id}")
}

#[sqlx::test]
async fn a_session_sees_only_its_own_tenant(pool: PgPool) {
    let home = persistence::single_tenant(&pool).await.unwrap();
    let practice = persistence::create_tenant(&pool, "Praxis Muster")
        .await
        .unwrap();
    let erika = session(&pool, account(&pool, "erika", home, Role::Owner).await).await;
    let max = session(&pool, account(&pool, "max", practice, Role::Owner).await).await;
    let home_case = case(&pool, home, "Haushalt 2026").await;
    let practice_case = case(&pool, practice, "Praxis 2026").await;
    let app = common::app_signed_out(pool.clone(), 8080).await;

    let list = send(&app, get("/", &max)).await;
    assert!(list.body.contains("Praxis 2026"));
    assert!(!list.body.contains("Haushalt 2026"));
    assert!(list.body.contains("Praxis Muster"));
    for path in [
        home_case.clone(),
        format!("{home_case}/entries"),
        format!("{home_case}/summary"),
        format!("{home_case}/case.json"),
    ] {
        let reply = send(&app, get(&path, &max)).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
        assert!(!reply.body.contains("Haushalt"), "{path}");
    }
    assert_eq!(
        send(&app, get(&practice_case, &max)).await.status,
        StatusCode::OK
    );
    assert_eq!(
        send(&app, get(&home_case, &erika)).await.status,
        StatusCode::OK
    );

    // A new case lands in the session's tenant.
    let reply = send(&app, post("/cases", "label=Neu&year=2026", &max)).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(cases::list(&pool, practice).await.unwrap().len(), 2);
    assert_eq!(cases::list(&pool, home).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn a_viewer_reads_but_changes_nothing(pool: PgPool) {
    let home = persistence::single_tenant(&pool).await.unwrap();
    let anna = session(&pool, account(&pool, "anna", home, Role::Viewer).await).await;
    let home_case = case(&pool, home, "Haushalt 2026").await;
    let app = common::app_signed_out(pool.clone(), 8080).await;

    let page = send(&app, get(&home_case, &anna)).await;
    assert_eq!(page.status, StatusCode::OK);
    let list = send(&app, get("/", &anna)).await;
    assert!(list.body.contains("Nur lesen"));
    assert!(
        !list.body.contains(r#"action="/cases""#),
        "no form to create a case"
    );

    let reply = send(&app, post("/cases", "label=Neu&year=2026", &anna)).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(reply.body.contains("<h1>Nur lesen</h1>"));
    let reply = send(
        &app,
        post(&format!("{home_case}/interview/loans"), "answer=yes", &anna),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(cases::list(&pool, home).await.unwrap().len(), 1);

    // The own password is no data of the tenant: it may change it (here
    // it has none, so the current one doesn't match).
    let reply = send(
        &app,
        post(
            "/account/password",
            "current_password=x&new_password=y",
            &anna,
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Logging out and the theme are not changes to data.
    let reply = send(&app, post("/theme", "theme=dark&back=%2F", &anna)).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    let reply = send(&app, post("/logout", "", &anna)).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
}

#[sqlx::test]
async fn switching_needs_a_membership_and_leads_to_the_start(pool: PgPool) {
    let home = persistence::single_tenant(&pool).await.unwrap();
    let practice = persistence::create_tenant(&pool, "Praxis Muster")
        .await
        .unwrap();
    let other = persistence::create_tenant(&pool, "Fremd").await.unwrap();
    let erika_id = account(&pool, "erika", home, Role::Owner).await;
    accounts::add_member(&pool, practice, erika_id, Role::Editor)
        .await
        .unwrap();
    let erika = session(&pool, erika_id).await;
    case(&pool, practice, "Praxis 2026").await;
    let app = common::app_signed_out(pool.clone(), 8080).await;

    let start = send(&app, get("/", &erika)).await;
    assert!(start.body.contains("Bereich wechseln"));
    assert!(
        start
            .body
            .contains(&format!(r#"name="tenant" value="{practice}""#))
    );
    assert!(!start.body.contains("Fremd"));

    let reply = send(&app, post("/tenant", &format!("tenant={practice}"), &erika)).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(reply.headers.get(header::LOCATION).unwrap(), "/?switched=1");
    let start = send(&app, get("/?switched=1", &erika)).await;
    assert!(start.body.contains("Praxis 2026"));
    assert!(start.body.contains("Jetzt im Bereich „Praxis Muster“"));

    // A tenant without membership, or nonsense, answers 404.
    for value in [other.to_string(), "kein-bereich".to_owned()] {
        let reply = send(&app, post("/tenant", &format!("tenant={value}"), &erika)).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{value}");
    }
    let start = send(&app, get("/", &erika)).await;
    assert!(start.body.contains("Praxis 2026"), "still in the practice");
}

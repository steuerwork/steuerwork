//! Signing in through the web interface: the first-run setup, login,
//! logout, and that nothing else opens without a session.

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use sqlx::PgPool;
use steuerwork::auth::{self, DisplayName, Username};
use steuerwork::domain::case::CaseLabel;
use steuerwork::domain::period::TaxYear;
use steuerwork::persistence::{self, accounts, cases};
use tower::ServiceExt;

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Reply {
    fn location(&self) -> Option<&str> {
        self.headers
            .get(header::LOCATION)
            .and_then(|value| value.to_str().ok())
    }

    /// The session token the reply sets, if any.
    fn session(&self) -> Option<String> {
        self.headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .find_map(|cookie| cookie.strip_prefix("steuerwork_session="))
            .map(|rest| rest[..rest.find(';').unwrap()].to_owned())
    }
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

fn get(path: &str, session: Option<&str>) -> Request<Body> {
    let mut request = Request::get(path).header(header::HOST, "localhost:8080");
    if let Some(token) = session {
        request = request.header(header::COOKIE, format!("steuerwork_session={token}"));
    }
    request.body(Body::empty()).unwrap()
}

fn post(path: &str, form: &str, session: Option<&str>) -> Request<Body> {
    let mut request = Request::post(path)
        .header(header::HOST, "localhost:8080")
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded");
    if let Some(token) = session {
        request = request.header(header::COOKIE, format!("steuerwork_session={token}"));
    }
    request.body(Body::from(form.to_owned())).unwrap()
}

const SETUP: &str = "code=test-code-0000-0000&display_name=Erika&username=Erika&password=pferd+batterie+heftklammer&tenant_name=Haushalt+Muster";

/// An account `erika` with the password `pferd batterie heftklammer`.
async fn erika(pool: &PgPool) {
    let tenant = persistence::single_tenant(pool).await.unwrap();
    let hash = auth::hash_password("pferd batterie heftklammer").unwrap();
    accounts::create(
        pool,
        &Username::parse("erika").unwrap(),
        &DisplayName::parse("Erika").unwrap(),
        Some(&hash),
        tenant,
        accounts::Role::Owner,
    )
    .await
    .unwrap();
}

#[sqlx::test]
async fn without_an_account_every_page_leads_to_the_setup(pool: PgPool) {
    let app = common::app_signed_out(pool, 8080).await;
    for path in [
        "/",
        "/knowledge",
        "/login",
        "/cases/00000000-0000-0000-0000-000000000000",
    ] {
        let reply = send(&app, get(path, None)).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER, "{path}");
        assert_eq!(reply.location(), Some("/setup"), "{path}");
    }
    let reply = send(&app, post("/cases", "label=X&year=2026", None)).await;
    assert_eq!(reply.location(), Some("/setup"));
    // Assets and health checks need no session.
    for path in ["/static/css/base.css", "/healthz", "/readyz"] {
        assert_eq!(
            send(&app, get(path, None)).await.status,
            StatusCode::OK,
            "{path}"
        );
    }
    let setup = send(&app, get("/setup", None)).await;
    assert_eq!(setup.status, StatusCode::OK);
    assert!(setup.body.contains("<h1>Willkommen bei SteuerWork</h1>"));
    assert!(setup.body.contains(r#"autocomplete="new-password""#));
    assert!(setup.body.contains(r#"value="Mein Haushalt""#));
    // No navigation and no account menu before signing in.
    assert!(!setup.body.contains("Hauptnavigation"));
    assert!(!setup.body.contains("/logout"));
}

#[sqlx::test]
async fn a_wrong_setup_code_stores_nothing(pool: PgPool) {
    let app = common::app_signed_out(pool.clone(), 8080).await;
    let form = SETUP.replace("test-code-0000-0000", "1111-2222");
    let reply = send(&app, post("/setup", &form, None)).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.body.contains("Dieser Einrichtungscode passt nicht."));
    // What was entered stays, except the password.
    assert!(reply.body.contains(r#"value="Erika""#));
    assert!(!reply.body.contains("heftklammer"));
    assert!(!accounts::any(&pool).await.unwrap());
}

#[sqlx::test]
async fn setup_errors_are_named_per_field(pool: PgPool) {
    let app = common::app_signed_out(pool.clone(), 8080).await;
    let form =
        "code=test-code-0000-0000&display_name=&username=j%C3%BCrgen&password=kurz&tenant_name=";
    let reply = send(&app, post("/setup", form, None)).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        reply
            .body
            .contains(r##"<a href="#display_name">Namen eingeben"##)
    );
    assert!(
        reply
            .body
            .contains(r##"<a href="#username">Nur Kleinbuchstaben"##)
    );
    assert!(reply.body.contains(r##"<a href="#tenant_name">"##));
    assert!(!accounts::any(&pool).await.unwrap());
}

#[sqlx::test]
async fn the_setup_creates_the_owner_signs_in_and_keeps_existing_cases(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    cases::create(
        &pool,
        tenant,
        &CaseLabel::parse("Vorher").unwrap(),
        TaxYear::new(2026).unwrap(),
    )
    .await
    .unwrap();
    let app = common::app_signed_out(pool.clone(), 8080).await;
    let page = send(&app, get("/setup", None)).await;
    assert!(page.body.contains("Der vorhandene Steuerfall gehört"));

    let reply = send(&app, post("/setup", SETUP, None)).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    assert_eq!(reply.location(), Some("/?welcome=1"));
    let cookie = reply
        .headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(cookie.contains("; HttpOnly"), "{cookie}");
    assert!(cookie.contains("; SameSite=Lax"), "{cookie}");
    let token = reply.session().unwrap();

    let start = send(&app, get("/?welcome=1", Some(&token))).await;
    assert_eq!(start.status, StatusCode::OK);
    assert!(start.body.contains("SteuerWork ist eingerichtet"));
    assert!(start.body.contains(">Vorher</a>"));
    assert!(start.body.contains("Erika"));
    assert!(start.body.contains("Haushalt Muster"));
    assert!(
        start
            .body
            .contains(r#"<form method="post" action="/logout">"#)
    );

    // The setup is gone for good, also for the signed-in owner.
    assert_eq!(
        send(&app, get("/setup", None)).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&app, post("/setup", SETUP, Some(&token))).await.status,
        StatusCode::NOT_FOUND
    );
    // The password is stored as an argon2id hash.
    let (_, hash) = accounts::password(&pool, &Username::parse("erika").unwrap())
        .await
        .unwrap()
        .unwrap();
    assert!(hash.starts_with("$argon2id$"));
}

#[sqlx::test]
async fn without_a_session_pages_lead_to_the_login_and_back(pool: PgPool) {
    erika(&pool).await;
    let app = common::app_signed_out(pool, 8080).await;
    let reply = send(&app, get("/knowledge?x=1", None)).await;
    assert_eq!(reply.location(), Some("/login?next=/knowledge%3Fx%3D1"));
    assert_eq!(send(&app, get("/", None)).await.location(), Some("/login"));

    let login = send(&app, get("/login?next=/knowledge%3Fx%3D1", None)).await;
    assert_eq!(login.status, StatusCode::OK);
    assert!(
        login
            .body
            .contains(r#"<input type="hidden" name="next" value="/knowledge?x=1">"#)
    );
    assert!(login.body.contains(r#"autocomplete="current-password""#));

    let form = "username=Erika&password=pferd+batterie+heftklammer&next=%2Fknowledge%3Fx%3D1";
    let reply = send(&app, post("/login", form, None)).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(reply.location(), Some("/knowledge?x=1"));
    let token = reply.session().unwrap();
    assert_eq!(
        send(&app, get("/knowledge", Some(&token))).await.status,
        StatusCode::OK
    );
    // Signed in, the login page leads on.
    assert_eq!(
        send(&app, get("/login", Some(&token))).await.location(),
        Some("/")
    );
}

#[sqlx::test]
async fn a_wrong_name_or_password_gets_the_same_answer(pool: PgPool) {
    erika(&pool).await;
    let app = common::app_signed_out(pool, 8080).await;
    for form in [
        "username=erika&password=falsch+falsch+falsch",
        "username=niemand&password=pferd+batterie+heftklammer",
        "username=x&password=",
    ] {
        let reply = send(&app, post("/login", form, None)).await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{form}");
        assert!(
            reply
                .body
                .contains("Benutzername oder Passwort stimmt nicht."),
            "{form}"
        );
        assert!(reply.session().is_none(), "{form}");
        assert!(!reply.body.contains("pferd"), "{form}");
    }
}

#[sqlx::test]
async fn the_login_never_leads_to_another_site(pool: PgPool) {
    erika(&pool).await;
    let app = common::app_signed_out(pool, 8080).await;
    for next in [
        "%2F%2Fevil.example",
        "https%3A%2F%2Fevil.example",
        "%2F%5Cevil.example",
    ] {
        let form = format!("username=erika&password=pferd+batterie+heftklammer&next={next}");
        let reply = send(&app, post("/login", &form, None)).await;
        assert_eq!(reply.location(), Some("/"), "{next}");
    }
}

#[sqlx::test]
async fn logging_out_ends_the_session(pool: PgPool) {
    erika(&pool).await;
    let app = common::app_signed_out(pool, 8080).await;
    let form = "username=erika&password=pferd+batterie+heftklammer";
    let token = send(&app, post("/login", form, None))
        .await
        .session()
        .unwrap();

    let csrf = format!("csrf={}", auth::csrf_token(&token));
    let reply = send(&app, post("/logout", &csrf, Some(&token))).await;
    assert_eq!(reply.location(), Some("/login?signed_out=1"));
    let cookie = reply
        .headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap();
    assert!(cookie.starts_with("steuerwork_session=; ") && cookie.contains("Max-Age=0"));
    let page = send(&app, get("/login?signed_out=1", None)).await;
    assert!(page.body.contains("Abgemeldet"));

    // The old token no longer opens anything; the login says why.
    let reply = send(&app, get("/knowledge", Some(&token))).await;
    assert_eq!(reply.location(), Some("/login?expired=1&next=/knowledge"));
}

#[sqlx::test]
async fn an_idle_session_expires_and_a_new_password_ends_all(pool: PgPool) {
    erika(&pool).await;
    let app = common::app_signed_out(pool.clone(), 8080).await;
    let form = "username=erika&password=pferd+batterie+heftklammer";
    let idle = send(&app, post("/login", form, None))
        .await
        .session()
        .unwrap();
    let active = send(&app, post("/login", form, None))
        .await
        .session()
        .unwrap();

    sqlx::query(
        "UPDATE session SET last_seen_at = now() - interval '13 hours' WHERE token_hash = $1",
    )
    .bind(&auth::token_hash(&idle)[..])
    .execute(&pool)
    .await
    .unwrap();
    assert!(
        send(&app, get("/", Some(&idle)))
            .await
            .location()
            .unwrap()
            .starts_with("/login?expired=1")
    );
    assert_eq!(
        send(&app, get("/", Some(&active))).await.status,
        StatusCode::OK
    );

    let hash = auth::hash_password("ein ganz neues passwort").unwrap();
    assert!(
        accounts::set_password(&pool, &Username::parse("erika").unwrap(), &hash)
            .await
            .unwrap()
    );
    assert!(
        send(&app, get("/", Some(&active)))
            .await
            .location()
            .unwrap()
            .starts_with("/login?expired=1")
    );
}

#[sqlx::test]
async fn a_login_from_another_site_is_refused(pool: PgPool) {
    erika(&pool).await;
    let app = common::app_signed_out(pool, 8080).await;
    let request = Request::post("/login")
        .header(header::HOST, "localhost:8080")
        .header("sec-fetch-site", "cross-site")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(
            "username=erika&password=pferd+batterie+heftklammer",
        ))
        .unwrap();
    assert_eq!(send(&app, request).await.status, StatusCode::FORBIDDEN);
}

/// A form posted in a session without that session's token changes
/// nothing: from another site that slipped past the origin checks, or a
/// page of an earlier login.
#[sqlx::test]
async fn a_form_without_its_session_token_changes_nothing(pool: PgPool) {
    erika(&pool).await;
    let app = common::app_signed_out(pool.clone(), 8080).await;
    let form = "username=erika&password=pferd+batterie+heftklammer";
    let token = send(&app, post("/login", form, None))
        .await
        .session()
        .unwrap();
    let earlier = send(&app, post("/login", form, None))
        .await
        .session()
        .unwrap();

    let start = send(&app, get("/", Some(&token))).await;
    let csrf = auth::csrf_token(&token);
    assert!(start.body.contains(&format!(
        r#"<input type="hidden" name="csrf" value="{csrf}">"#
    )));

    for body in [
        "label=Fremd&year=2026".to_owned(),
        "csrf=&label=Fremd&year=2026".to_owned(),
        format!("csrf={}&label=Fremd&year=2026", auth::csrf_token(&earlier)),
        format!("label=Fremd&year=2026&csrf={csrf}"),
    ] {
        let reply = send(&app, post("/cases", &body, Some(&token))).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{body}");
        assert!(
            reply.body.contains("<h1>Formular abgelaufen</h1>"),
            "{body}"
        );
    }
    // Logging out needs it too.
    let reply = send(&app, post("/logout", "", Some(&token))).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    assert!(cases::list(&pool, tenant).await.unwrap().is_empty());

    // With the token in front, the same form works.
    let body = format!("csrf={csrf}&label=Eigen&year=2026");
    let reply = send(&app, post("/cases", &body, Some(&token))).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    assert_eq!(cases::list(&pool, tenant).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn an_upload_without_its_token_is_refused_before_it_is_read(pool: PgPool) {
    erika(&pool).await;
    let app = common::app_signed_out(pool.clone(), 8080).await;
    let form = "username=erika&password=pferd+batterie+heftklammer";
    let token = send(&app, post("/login", form, None))
        .await
        .session()
        .unwrap();
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = cases::create(
        &pool,
        tenant,
        &CaseLabel::parse("Fall").unwrap(),
        TaxYear::new(2026).unwrap(),
    )
    .await
    .unwrap();
    let body =
        "--b\r\nContent-Disposition: form-data; name=\"text\"\r\n\r\nDatum\tBetrag\r\n--b--\r\n";
    let request = Request::post(format!("/cases/{case}/entries/import"))
        .header(header::HOST, "localhost:8080")
        .header("sec-fetch-site", "same-origin")
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=b")
        .header(header::COOKIE, format!("steuerwork_session={token}"))
        .body(Body::from(body))
        .unwrap();
    assert_eq!(send(&app, request).await.status, StatusCode::FORBIDDEN);
}

#[sqlx::test]
async fn repeated_failures_make_the_login_wait(pool: PgPool) {
    erika(&pool).await;
    let app = common::app_signed_out(pool, 8080).await;
    for attempt in 1..=5 {
        let reply = send(
            &app,
            post(
                "/login",
                "username=erika&password=falsch+falsch+falsch",
                None,
            ),
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY, "{attempt}");
    }
    // Now even the right password waits, and an unknown name counts alike.
    let reply = send(
        &app,
        post(
            "/login",
            "username=Erika&password=pferd+batterie+heftklammer",
            None,
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(
        reply
            .body
            .contains("Zu viele Versuche. In einer Minute noch einmal versuchen.")
    );
    assert!(reply.session().is_none());
    for _ in 0..5 {
        send(&app, post("/login", "username=niemand&password=x", None)).await;
    }
    let reply = send(&app, post("/login", "username=niemand&password=x", None)).await;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test]
async fn changing_the_password_ends_other_sessions_and_keeps_this_one(pool: PgPool) {
    erika(&pool).await;
    let app = common::app_signed_out(pool, 8080).await;
    let login = "username=erika&password=pferd+batterie+heftklammer";
    let here = send(&app, post("/login", login, None))
        .await
        .session()
        .unwrap();
    let elsewhere = send(&app, post("/login", login, None))
        .await
        .session()
        .unwrap();
    let form = |current: &str, new: &str| {
        format!(
            "csrf={}&current_password={current}&new_password={new}",
            auth::csrf_token(&here)
        )
    };

    let page = send(&app, get("/account/password", Some(&here))).await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains(r#"autocomplete="new-password""#));
    let start = send(&app, get("/", Some(&here))).await;
    assert!(
        start
            .body
            .contains(r#"<a href="/account/password">Passwort ändern</a>"#)
    );

    let reply = send(
        &app,
        post(
            "/account/password",
            &form("falsch", "ein+ganz+neues+passwort"),
            Some(&here),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.body.contains("Das bisherige Passwort stimmt nicht."));
    assert!(
        !reply.body.contains("ganz neues"),
        "no password is shown again"
    );
    let reply = send(
        &app,
        post(
            "/account/password",
            &form("pferd+batterie+heftklammer", "kurz"),
            Some(&here),
        ),
    )
    .await;
    assert!(reply.body.contains("mindestens 12 Zeichen"));

    let reply = send(
        &app,
        post(
            "/account/password",
            &form("pferd+batterie+heftklammer", "ein+ganz+neues+passwort"),
            Some(&here),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.body);
    assert_eq!(reply.location(), Some("/?password_changed=1"));
    let renewed = reply.session().unwrap();
    assert_ne!(renewed, here);
    let start = send(&app, get("/?password_changed=1", Some(&renewed))).await;
    assert!(start.body.contains("Passwort geändert"));
    for old in [&here, &elsewhere] {
        assert!(
            send(&app, get("/", Some(old)))
                .await
                .location()
                .unwrap()
                .starts_with("/login")
        );
    }
    let reply = send(
        &app,
        post(
            "/login",
            "username=erika&password=ein+ganz+neues+passwort",
            None,
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
}

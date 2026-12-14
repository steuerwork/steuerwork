//! Signing in: the first-run setup, login, logout and the guard that
//! sends everyone without a session to one of them.
//!
//! SteuerWork always asks for a login, also on loopback for one person:
//! loopback is no boundary against other users of the machine, and
//! several tenants need real accounts. While no account exists, every
//! page leads to the setup, which needs the one-time code `serve` prints.

use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::time::Instant;

use askama::Template;
use axum::Extension;
use axum::Form;
use axum::extract::{ConnectInfo, FromRequestParts, Query, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

use super::theme::{Theme, is_local_path};
use super::{AppState, Nav, Shell, database_error, internal_error, not_found, render_with_status};
use super::{csrf, security, throttle};
use crate::auth::{
    self, DisplayName, DisplayNameError, PASSWORD_MIN_CHARS, PasswordError, Token, Username,
    UsernameError,
};
use crate::persistence::TenantId;
use crate::persistence::accounts::{self, ABSOLUTE_TIMEOUT_SECONDS, Role, SetUp, SignedIn};

const SESSION_COOKIE: &str = "steuerwork_session";

pub(super) const LOGIN_PATH: &str = "/login";
pub(super) const SETUP_PATH: &str = "/setup";
pub(super) const LOGOUT_PATH: &str = "/logout";
pub(super) const TENANT_PATH: &str = "/tenant";
pub(super) const PASSWORD_PATH: &str = "/account/password";

/// Who is looking at a page, and in which theme: what every page's shell
/// needs. The account is there on every page behind the guard.
#[derive(Clone)]
pub(super) struct Viewer {
    pub(super) theme: Theme,
    pub(super) signed_in: Option<SignedIn>,
    /// The token the session's forms carry.
    pub(super) csrf: Option<String>,
}

/// The form token of the request's session, for the page's forms.
#[derive(Clone)]
struct FormToken(String);

impl<S: Send + Sync> FromRequestParts<S> for Viewer {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Infallible> {
        Ok(Self {
            theme: Theme::from_request_parts(parts, state).await?,
            signed_in: parts.extensions.get::<SignedIn>().cloned(),
            csrf: parts
                .extensions
                .get::<FormToken>()
                .map(|token| token.0.clone()),
        })
    }
}

/// Paths that need no session: assets, health checks, signing in and the
/// theme switch on the login page.
fn is_open(path: &str) -> bool {
    path.starts_with("/static/")
        || matches!(
            path,
            "/healthz" | "/readyz" | LOGIN_PATH | SETUP_PATH | "/theme"
        )
}

/// The session token the browser sent, if any.
fn session_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == SESSION_COOKIE)
        .map(|(_, value)| value)
}

/// Lets a request through with its account, or sends it to the setup or
/// the login. Assets and health checks pass without a database query.
pub(super) async fn guard(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path().to_owned();
    let path = path.as_str();
    if path.starts_with("/static/") || matches!(path, "/healthz" | "/readyz") {
        return next.run(request).await;
    }
    let session = session_token(request.headers()).map(str::to_owned);
    let token = session.as_deref().map(auth::token_hash);
    let signed_in = match token {
        Some(hash) => match accounts::session(&state.pool, &hash).await {
            Ok(signed_in) => signed_in,
            Err(err) => return database_error(&err),
        },
        None => None,
    };
    if let (Some(signed_in), Some(session)) = (signed_in, session) {
        // Every change in a session carries its form token, except signing
        // in again, which has no session to take it from.
        if !security::is_safe(request.method()) && !matches!(path, LOGIN_PATH | SETUP_PATH) {
            let (parts, body) = request.into_parts();
            let (sent, body) = csrf::first_field(&parts.headers, body).await;
            if !sent.is_some_and(|sent| auth::csrf_matches(&session, &sent)) {
                return form_expired(Viewer {
                    theme: Theme::from_cookie(&parts.headers),
                    csrf: Some(auth::csrf_token(&session)),
                    signed_in: Some(signed_in),
                });
            }
            // A viewer may sign out, pick a theme, switch and change the
            // own password, but change no data.
            if signed_in.role == Role::Viewer
                && !matches!(path, LOGOUT_PATH | TENANT_PATH | PASSWORD_PATH | "/theme")
            {
                return read_only(Viewer {
                    theme: Theme::from_cookie(&parts.headers),
                    csrf: Some(auth::csrf_token(&session)),
                    signed_in: Some(signed_in),
                });
            }
            request = Request::from_parts(parts, body);
        }
        request
            .extensions_mut()
            .insert(FormToken(auth::csrf_token(&session)));
        request.extensions_mut().insert(signed_in);
        return next.run(request).await;
    }
    if is_open(path) {
        return next.run(request).await;
    }
    match accounts::any(&state.pool).await {
        Ok(false) => Redirect::to(SETUP_PATH).into_response(),
        Ok(true) => {
            // Only a page that was asked for is worth returning to; after a
            // form post, the page it came from is lost anyway.
            let back = (request.method() == axum::http::Method::GET)
                .then(|| request.uri().path_and_query().map(|p| p.as_str()))
                .flatten()
                .filter(|back| *back != "/" && is_local_path(back));
            Redirect::to(&login_url(back, token.is_some())).into_response()
        }
        Err(err) => database_error(&err),
    }
}

#[derive(Template)]
#[template(path = "form_expired.html")]
struct FormExpiredPage {
    shell: Shell,
}

/// A form without its session's token: from another site, or from a page
/// of an earlier login. Nothing was changed.
fn form_expired(viewer: Viewer) -> Response {
    render_with_status(
        StatusCode::FORBIDDEN,
        &FormExpiredPage {
            shell: Shell::new(Nav::Account, &viewer, &Uri::from_static("/")),
        },
    )
}

#[derive(Template)]
#[template(path = "read_only.html")]
struct ReadOnlyPage {
    shell: Shell,
}

/// A change asked for by an account that may only read here.
fn read_only(viewer: Viewer) -> Response {
    render_with_status(
        StatusCode::FORBIDDEN,
        &ReadOnlyPage {
            shell: Shell::new(Nav::Account, &viewer, &Uri::from_static("/")),
        },
    )
}

fn login_url(back: Option<&str>, expired: bool) -> String {
    let mut query = Vec::new();
    if expired {
        query.push("expired=1".to_owned());
    }
    if let Some(back) = back {
        query.push(format!("next={}", encode(back)));
    }
    if query.is_empty() {
        LOGIN_PATH.to_owned()
    } else {
        format!("{LOGIN_PATH}?{}", query.join("&"))
    }
}

/// Percent-encodes everything but unreserved characters and `/`.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                char::from(byte).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

fn session_cookie(token: &str) -> String {
    format!(
        "{SESSION_COOKIE}={token}; Path=/; Max-Age={ABSOLUTE_TIMEOUT_SECONDS}; SameSite=Lax; HttpOnly"
    )
}

fn with_cookie(mut response: Response, cookie: &str) -> Response {
    if let Ok(value) = HeaderValue::from_str(cookie) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    response
}

/// Starts a session for `account` and sends the browser to `target`.
async fn sign_in(state: &AppState, account: accounts::AccountId, target: &str) -> Response {
    let Ok(token) = Token::generate() else {
        return internal_error();
    };
    match accounts::start_session(&state.pool, account, &token.hash).await {
        Ok(true) => with_cookie(
            Redirect::to(target).into_response(),
            &session_cookie(&token.text),
        ),
        Ok(false) => internal_error(),
        Err(err) => database_error(&err),
    }
}

// The setup.

#[derive(Default, Deserialize)]
pub(super) struct SetupForm {
    code: String,
    display_name: String,
    username: String,
    password: String,
    tenant_name: String,
}

#[derive(Default)]
struct SetupErrors {
    code: Option<&'static str>,
    display_name: Option<&'static str>,
    username: Option<String>,
    password: Option<String>,
    tenant_name: Option<&'static str>,
}

impl SetupErrors {
    fn any(&self) -> bool {
        self.code.is_some()
            || self.display_name.is_some()
            || self.username.is_some()
            || self.password.is_some()
            || self.tenant_name.is_some()
    }
}

#[derive(Template)]
#[template(path = "setup.html")]
struct SetupPage {
    shell: Shell,
    form: SetupForm,
    errors: SetupErrors,
    /// Cases from before accounts, which the new owner takes over.
    cases: usize,
}

impl SetupPage {
    fn has_errors(&self) -> bool {
        self.errors.any()
    }
}

const DEFAULT_TENANT_NAME: &str = "Mein Haushalt";

async fn setup_page(
    state: &AppState,
    viewer: Viewer,
    form: SetupForm,
    errors: SetupErrors,
) -> Response {
    let cases: i64 = match sqlx::query_scalar("SELECT count(*) FROM tax_case")
        .fetch_one(&state.pool)
        .await
    {
        Ok(cases) => cases,
        Err(err) => return database_error(&err),
    };
    let status = if errors.any() {
        StatusCode::UNPROCESSABLE_ENTITY
    } else {
        StatusCode::OK
    };
    render_with_status(
        status,
        &SetupPage {
            shell: Shell::new(Nav::Account, &viewer, &Uri::from_static(SETUP_PATH)),
            form: SetupForm {
                password: String::new(),
                ..form
            },
            errors,
            cases: usize::try_from(cases).unwrap_or(0),
        },
    )
}

/// The setup while no account exists; afterwards there is none.
pub(super) async fn setup_form(State(state): State<AppState>, viewer: Viewer) -> Response {
    match accounts::any(&state.pool).await {
        Ok(false) => {}
        Ok(true) => return not_found().await,
        Err(err) => return database_error(&err),
    }
    let form = SetupForm {
        tenant_name: DEFAULT_TENANT_NAME.to_owned(),
        ..SetupForm::default()
    };
    setup_page(&state, viewer, form, SetupErrors::default()).await
}

pub(super) async fn setup(
    State(state): State<AppState>,
    viewer: Viewer,
    Form(form): Form<SetupForm>,
) -> Response {
    match accounts::any(&state.pool).await {
        Ok(false) => {}
        Ok(true) => return not_found().await,
        Err(err) => return database_error(&err),
    }
    let mut errors = SetupErrors::default();
    if !state
        .setup
        .as_ref()
        .is_some_and(|code| code.matches(&form.code))
    {
        errors.code = Some(if form.code.trim().is_empty() {
            "Einrichtungscode eingeben. Er steht in der Ausgabe von SteuerWork beim Start."
        } else {
            "Dieser Einrichtungscode passt nicht. Den Code aus der letzten Ausgabe beim Start verwenden; nach einem Neustart gilt ein neuer."
        });
    }
    let display_name = DisplayName::parse(&form.display_name)
        .map_err(|err| {
            errors.display_name = Some(match err {
                DisplayNameError::Empty => "Namen eingeben, zum Beispiel „Erika“.",
                DisplayNameError::TooLong => "Namen auf höchstens 60 Zeichen kürzen.",
            });
        })
        .ok();
    let username = Username::parse(&form.username)
        .map_err(|err| errors.username = Some(username_message(err)))
        .ok();
    if let Some(username) = &username
        && let Err(err) = auth::check_new_password(&form.password, username)
    {
        errors.password = Some(password_message(err));
    }
    let tenant_name = form
        .tenant_name
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if tenant_name.is_empty() {
        errors.tenant_name = Some("Namen für den Bereich eingeben, zum Beispiel „Mein Haushalt“.");
    } else if tenant_name.chars().count() > 60 {
        errors.tenant_name = Some("Namen des Bereichs auf höchstens 60 Zeichen kürzen.");
    }
    let (Some(display_name), Some(username), false) = (display_name, username, errors.any()) else {
        return setup_page(&state, viewer, form, errors).await;
    };
    let password = form.password.clone();
    let Ok(Ok(hash)) = tokio::task::spawn_blocking(move || auth::hash_password(&password)).await
    else {
        return internal_error();
    };
    match accounts::set_up(&state.pool, &username, &display_name, &hash, &tenant_name).await {
        Ok(SetUp::Yes(account)) => sign_in(&state, account, "/?welcome=1").await,
        Ok(SetUp::AlreadyDone) => Redirect::to(LOGIN_PATH).into_response(),
        Err(err) => database_error(&err),
    }
}

fn username_message(err: UsernameError) -> String {
    match err {
        UsernameError::Empty => "Benutzernamen eingeben, zum Beispiel „erika“.".to_owned(),
        UsernameError::TooShort => format!(
            "Benutzernamen mit mindestens {} Zeichen wählen.",
            Username::MIN_CHARS
        ),
        UsernameError::TooLong => format!(
            "Benutzernamen auf höchstens {} Zeichen kürzen.",
            Username::MAX_CHARS
        ),
        UsernameError::Characters => {
            "Nur Kleinbuchstaben ohne Umlaute, Ziffern, Punkt, Binde- und Unterstrich verwenden."
                .to_owned()
        }
    }
}

fn password_message(err: PasswordError) -> String {
    match err {
        PasswordError::TooShort => format!(
            "Passwort mit mindestens {PASSWORD_MIN_CHARS} Zeichen wählen. Mehrere Wörter lassen sich gut merken."
        ),
        PasswordError::TooLong => "Passwort kürzer wählen.".to_owned(),
        PasswordError::IsUsername => {
            "Ein anderes Passwort als den Benutzernamen wählen.".to_owned()
        }
        PasswordError::Common => {
            "Dieses Passwort ist sehr verbreitet und leicht zu erraten. Ein anderes wählen."
                .to_owned()
        }
    }
}

// Login and logout.

#[derive(Default, Deserialize)]
pub(super) struct LoginQuery {
    next: Option<String>,
    expired: Option<String>,
    signed_out: Option<String>,
}

#[derive(Default, Deserialize)]
pub(super) struct LoginForm {
    username: String,
    password: String,
    next: Option<String>,
}

#[derive(Template)]
#[template(path = "login.html")]
struct LoginPage {
    shell: Shell,
    username: String,
    /// Where to go after signing in.
    next: Option<String>,
    error: bool,
    /// How long to wait after too many failures, in words.
    wait: Option<String>,
    expired: bool,
    signed_out: bool,
}

impl LoginPage {
    fn has_errors(&self) -> bool {
        self.error || self.wait.is_some()
    }
}

/// The client's address, as `serve` records it; none in tests that call
/// the router directly.
fn client(connect: Option<Extension<ConnectInfo<SocketAddr>>>) -> Option<IpAddr> {
    connect.map(|Extension(ConnectInfo(address))| address.ip())
}

fn safe_next(next: Option<String>) -> Option<String> {
    next.filter(|next| is_local_path(next))
}

pub(super) async fn login_form(
    State(state): State<AppState>,
    viewer: Viewer,
    Query(query): Query<LoginQuery>,
) -> Response {
    if viewer.signed_in.is_some() {
        return Redirect::to(safe_next(query.next).as_deref().unwrap_or("/")).into_response();
    }
    match accounts::any(&state.pool).await {
        Ok(true) => {}
        Ok(false) => return Redirect::to(SETUP_PATH).into_response(),
        Err(err) => return database_error(&err),
    }
    render_with_status(
        StatusCode::OK,
        &LoginPage {
            shell: Shell::new(Nav::Account, &viewer, &Uri::from_static(LOGIN_PATH)),
            username: String::new(),
            next: safe_next(query.next),
            error: false,
            wait: None,
            expired: query.expired.is_some(),
            signed_out: query.signed_out.is_some(),
        },
    )
}

pub(super) async fn login(
    State(state): State<AppState>,
    viewer: Viewer,
    connect: Option<Extension<ConnectInfo<SocketAddr>>>,
    Form(form): Form<LoginForm>,
) -> Response {
    let next = safe_next(form.next);
    let address = client(connect);
    let refused = |wait: Option<String>| {
        let status = if wait.is_some() {
            StatusCode::TOO_MANY_REQUESTS
        } else {
            StatusCode::UNPROCESSABLE_ENTITY
        };
        render_with_status(
            status,
            &LoginPage {
                shell: Shell::new(Nav::Account, &viewer, &Uri::from_static(LOGIN_PATH)),
                username: form.username.trim().to_owned(),
                next: next.clone(),
                error: wait.is_none(),
                wait,
                expired: false,
                signed_out: false,
            },
        )
    };
    // Waiting is decided before the password is looked at, so a right
    // password during the wait tells nothing either.
    let wait = state.throttle.wait(&form.username, address, Instant::now());
    if !wait.is_zero() {
        return refused(Some(throttle::in_words(wait)));
    }
    let found = match Username::parse(&form.username) {
        Ok(username) => match accounts::password(&state.pool, &username).await {
            Ok(found) => found,
            Err(err) => return database_error(&err),
        },
        Err(_) => None,
    };
    // A missing account costs the same time as a wrong password.
    let (account, hash) = match found {
        Some((account, hash)) => (Some(account), hash),
        None => (None, auth::dummy_hash().to_owned()),
    };
    let password = form.password.clone();
    let Ok(matches) =
        tokio::task::spawn_blocking(move || auth::verify_password(&password, &hash)).await
    else {
        return internal_error();
    };
    match account {
        Some(account) if matches => {
            state.throttle.succeeded(&form.username);
            sign_in(&state, account, next.as_deref().unwrap_or("/")).await
        }
        _ => {
            state
                .throttle
                .failed(&form.username, address, Instant::now());
            refused(None)
        }
    }
}

#[derive(Deserialize)]
pub(super) struct SwitchForm {
    tenant: String,
}

/// Lets the session work in another of the account's tenants, and starts
/// there: no page of one tenant leads into another.
pub(super) async fn switch_tenant(
    State(state): State<AppState>,
    headers: HeaderMap,
    Form(form): Form<SwitchForm>,
) -> Response {
    let (Some(tenant), Some(token)) = (TenantId::parse(&form.tenant), session_token(&headers))
    else {
        return not_found().await;
    };
    match accounts::switch_tenant(&state.pool, &auth::token_hash(token), tenant).await {
        Ok(true) => Redirect::to("/?switched=1").into_response(),
        Ok(false) => not_found().await,
        Err(err) => database_error(&err),
    }
}

// Changing the password.

#[derive(Default, Deserialize)]
pub(super) struct PasswordForm {
    current_password: String,
    new_password: String,
}

#[derive(Default)]
struct PasswordErrors {
    current: Option<String>,
    new: Option<String>,
}

#[derive(Template)]
#[template(path = "password.html")]
struct PasswordPage {
    shell: Shell,
    errors: PasswordErrors,
}

impl PasswordPage {
    fn has_errors(&self) -> bool {
        self.errors.current.is_some() || self.errors.new.is_some()
    }
}

fn password_page(viewer: &Viewer, errors: PasswordErrors) -> Response {
    let status = if errors.current.is_some() || errors.new.is_some() {
        StatusCode::UNPROCESSABLE_ENTITY
    } else {
        StatusCode::OK
    };
    render_with_status(
        status,
        &PasswordPage {
            shell: Shell::new(Nav::Account, viewer, &Uri::from_static(PASSWORD_PATH)),
            errors,
        },
    )
}

pub(super) async fn password_form(viewer: Viewer) -> Response {
    password_page(&viewer, PasswordErrors::default())
}

/// Sets a new password after checking the current one, ends every other
/// session of the account and keeps this browser signed in.
pub(super) async fn change_password(
    State(state): State<AppState>,
    viewer: Viewer,
    connect: Option<Extension<ConnectInfo<SocketAddr>>>,
    Form(form): Form<PasswordForm>,
) -> Response {
    let Some(signed_in) = viewer.signed_in.clone() else {
        return internal_error();
    };
    let address = client(connect);
    let wait = state
        .throttle
        .wait(&signed_in.username, address, Instant::now());
    if !wait.is_zero() {
        let errors = PasswordErrors {
            current: Some(format!(
                "Zu viele Versuche. In {} noch einmal versuchen.",
                throttle::in_words(wait)
            )),
            new: None,
        };
        return password_page(&viewer, errors);
    }
    let stored = match accounts::password_of(&state.pool, signed_in.account).await {
        Ok(stored) => stored.unwrap_or_else(|| auth::dummy_hash().to_owned()),
        Err(err) => return database_error(&err),
    };
    let current = form.current_password.clone();
    let Ok(matches) =
        tokio::task::spawn_blocking(move || auth::verify_password(&current, &stored)).await
    else {
        return internal_error();
    };
    let mut errors = PasswordErrors::default();
    if !matches {
        state
            .throttle
            .failed(&signed_in.username, address, Instant::now());
        errors.current = Some("Das bisherige Passwort stimmt nicht.".to_owned());
    }
    let username = Username::parse(&signed_in.username);
    match &username {
        Ok(username) => {
            if let Err(err) = auth::check_new_password(&form.new_password, username) {
                errors.new = Some(password_message(err));
            } else if form.new_password == form.current_password {
                errors.new = Some("Ein anderes als das bisherige Passwort wählen.".to_owned());
            }
        }
        Err(_) => return internal_error(),
    }
    if errors.current.is_some() || errors.new.is_some() {
        return password_page(&viewer, errors);
    }
    let new = form.new_password;
    let Ok(Ok(hash)) = tokio::task::spawn_blocking(move || auth::hash_password(&new)).await else {
        return internal_error();
    };
    if let Err(err) = accounts::set_password_of(&state.pool, signed_in.account, &hash).await {
        return database_error(&err);
    }
    state.throttle.succeeded(&signed_in.username);
    sign_in(&state, signed_in.account, "/?password_changed=1").await
}

/// Ends the session and clears its cookie.
pub(super) async fn logout(State(state): State<AppState>, request: Request) -> Response {
    if let Some(token) = session_token(request.headers())
        && let Err(err) = accounts::end_session(&state.pool, &auth::token_hash(token)).await
    {
        return database_error(&err);
    }
    with_cookie(
        Redirect::to(&format!("{LOGIN_PATH}?signed_out=1")).into_response(),
        &format!("{SESSION_COOKIE}=; Path=/; Max-Age=0; SameSite=Lax; HttpOnly"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_login_returns_only_to_local_paths() {
        assert_eq!(login_url(None, false), "/login");
        assert_eq!(
            login_url(Some("/cases/1?x=a b"), true),
            "/login?expired=1&next=/cases/1%3Fx%3Da%20b"
        );
        assert_eq!(safe_next(Some("//evil.example".to_owned())), None);
        assert_eq!(safe_next(Some("https://evil.example".to_owned())), None);
        assert_eq!(
            safe_next(Some("/cases".to_owned())).as_deref(),
            Some("/cases")
        );
    }

    #[test]
    fn only_assets_health_and_signing_in_are_open() {
        for path in [
            "/static/css/base.css",
            "/healthz",
            "/readyz",
            "/login",
            "/setup",
            "/theme",
        ] {
            assert!(is_open(path), "{path}");
        }
        for path in [
            "/",
            "/cases",
            "/logout",
            "/knowledge",
            "/login/x",
            "/setupx",
        ] {
            assert!(!is_open(path), "{path}");
        }
    }

    #[test]
    fn the_session_cookie_is_found_among_others() {
        let mut headers = HeaderMap::new();
        headers.append(header::COOKIE, HeaderValue::from_static("theme=dark"));
        headers.append(
            header::COOKIE,
            HeaderValue::from_static("a=b; steuerwork_session=abc"),
        );
        assert_eq!(session_token(&headers), Some("abc"));
    }
}

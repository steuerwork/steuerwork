//! The web interface: server-rendered German pages and their assets.

mod assets;
mod auth;
mod calculation;
mod case_file;
mod cases;
mod columns;
#[cfg(debug_assertions)]
mod components;
mod corrections;
mod csrf;
mod dashboard;
mod entries;
mod entry_table;
mod export;
mod import;
mod interview;
mod interview_text;
mod knowledge;
mod security;
mod summary;
mod theme;
mod throttle;

pub use security::Origins;

use std::net::SocketAddr;
use std::sync::Arc;

use askama::Template;
use axum::extract::{DefaultBodyLimit, FromRequestParts, State};
use axum::http::request::Parts;
use axum::http::{StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Router, middleware};
use sqlx::PgPool;
use tokio::net::TcpListener;

use crate::auth::SetupCode;
use crate::domain::period::TaxYear;
use crate::persistence::TenantId;
use crate::persistence::accounts::{Role, SignedIn};
use crate::persistence::cases::{Case, CaseId};
use auth::Viewer;
use theme::Theme;

/// What all requests share: the database and the setup code.
#[derive(Clone)]
pub struct AppState {
    pool: PgPool,
    /// The code the first-run setup asks for; `None` once it can't be
    /// used, or when none was printed.
    setup: Option<Arc<SetupCode>>,
    /// Failed logins, which slow down further ones.
    throttle: Arc<throttle::Throttle>,
}

impl AppState {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            setup: None,
            throttle: Arc::default(),
        }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Accepts `code` in the first-run setup.
    pub fn with_setup_code(mut self, code: SetupCode) -> Self {
        self.setup = Some(Arc::new(code));
        self
    }
}

/// Why the server refuses a listen address.
#[derive(Debug, PartialEq, Eq)]
pub enum ListenError {
    /// The text is not an `IP:port` socket address.
    Invalid,
    /// The address is reachable from other machines. Without accounts and
    /// TLS nothing protects the data there, so only loopback is allowed.
    NotLoopback,
}

/// The address the server listens on when none is given.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:8080";

/// Where the process runs, which decides the addresses it may listen on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    /// Directly on a machine: loopback only.
    Machine,
    /// In a container. Its loopback is unreachable from the host, so it
    /// must listen on all of the container's interfaces; the protection
    /// is that the host publishes the port on its own loopback only.
    Container,
}

/// Parses a listen address and accepts only addresses allowed on `host`:
/// loopback anywhere, and in a container also all interfaces
/// (`0.0.0.0` or `[::]`), but never one specific outside address.
pub fn listen_address(text: &str, host: Host) -> Result<SocketAddr, ListenError> {
    let addr: SocketAddr = text.parse().map_err(|_| ListenError::Invalid)?;
    let ip = addr.ip();
    if ip.is_loopback() || (host == Host::Container && ip.is_unspecified()) {
        Ok(addr)
    } else {
        Err(ListenError::NotLoopback)
    }
}

/// Serves the web interface on an already bound listener until Ctrl+C or,
/// as container runtimes send it, SIGTERM.
///
/// `origins` are the names browsers use to reach it. Behind a container's
/// port mapping their port can differ from the listening port.
pub async fn serve(
    listener: TcpListener,
    origins: Origins,
    state: AppState,
) -> std::io::Result<()> {
    // With each client's address, which limits failed logins.
    axum::serve(
        listener,
        router(origins, state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
}

async fn shutdown_signal() {
    // If a handler cannot be installed, wait for the other one.
    let interrupt = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }
}

/// All routes of the web interface, answering only to `origins`.
pub fn router(origins: Origins, state: AppState) -> Router {
    let routes = Router::new()
        .route("/", get(cases::overview))
        .route("/cases", post(cases::create))
        .route("/cases/{case}", get(dashboard::show))
        .route("/cases/{case}/interview", get(interview::summary))
        .route(
            "/cases/{case}/interview/{question}",
            get(interview::question).post(interview::answer),
        )
        .route(
            "/cases/{case}/entries",
            get(entries::list).post(entries::create),
        )
        .route(
            "/cases/{case}/entries/import",
            get(import::form)
                .post(import::submit)
                .layer(DefaultBodyLimit::max(import::BODY_LIMIT)),
        )
        .route("/cases/{case}/entries/import/{batch}", get(import::batch))
        .route("/cases/{case}/entries/{entry}", get(corrections::show))
        .route(
            "/cases/{case}/entries/{entry}/correct",
            get(corrections::correct_form).post(corrections::correct),
        )
        .route(
            "/cases/{case}/entries/{entry}/cancel",
            get(corrections::cancel_form).post(corrections::cancel),
        )
        .route("/cases/{case}/calculation", get(calculation::show))
        .route("/cases/{case}/summary", get(summary::show))
        .route("/cases/{case}/payments.csv", get(export::payments))
        .route("/cases/{case}/case.json", get(case_file::download))
        .route(knowledge::INDEX_PATH, get(knowledge::index))
        .route("/knowledge/{article}", get(knowledge::show))
        .route("/theme", post(theme::choose))
        .route(auth::SETUP_PATH, get(auth::setup_form).post(auth::setup))
        .route(auth::LOGIN_PATH, get(auth::login_form).post(auth::login))
        .route(auth::LOGOUT_PATH, post(auth::logout))
        .route(auth::TENANT_PATH, post(auth::switch_tenant))
        .route(
            auth::PASSWORD_PATH,
            get(auth::password_form).post(auth::change_password),
        )
        .route("/healthz", get(healthz))
        .route("/readyz", get(readyz))
        .route("/static/{*path}", get(assets::serve));
    // The component guide is a development tool: release builds lack it.
    #[cfg(debug_assertions)]
    let routes = routes.route(components::PATH, get(components::show));
    routes
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(state.clone(), auth::guard))
        .with_state(state)
        // The last layer added runs first: rejections get headers too.
        .layer(middleware::from_fn_with_state(
            origins,
            security::check_request,
        ))
        .layer(middleware::from_fn(security::set_headers))
}

/// What a signed-in request works with: the database and the tenant of
/// its session. Handlers of tenant data take this, never the shared
/// [`AppState`], so they can't act for another tenant.
#[derive(Clone)]
struct Scope {
    pool: PgPool,
    tenant: TenantId,
}

impl FromRequestParts<AppState> for Scope {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        // The guard lets no request without a session reach a handler that
        // asks for this.
        match parts.extensions.get::<SignedIn>() {
            Some(signed_in) => Ok(Self {
                pool: state.pool.clone(),
                tenant: signed_in.tenant,
            }),
            None => Err(internal_error()),
        }
    }
}

/// What the page shell around every page needs to know.
#[derive(Clone)]
struct Shell {
    nav: Nav,
    theme: Theme,
    /// Path of the current page, where the theme form returns to.
    path: String,
    version: &'static str,
    source_url: &'static str,
    /// The case the page is about, shown as context on every page of it.
    case: Option<CaseContext>,
    /// Who is signed in; `None` on the login and setup pages.
    account: Option<AccountMenu>,
    /// The token every form of the session sends first.
    csrf: Option<String>,
}

/// The account menu in the header.
#[derive(Clone)]
struct AccountMenu {
    display_name: String,
    tenant_name: String,
    /// What the account may do in the tenant, in words.
    role: &'static str,
    /// The account's other tenants: id and name.
    others: Vec<(String, String)>,
}

#[derive(Clone)]
struct CaseContext {
    label: String,
    tax_year: Option<TaxYear>,
    overview_url: String,
    interview_url: String,
    entries_url: String,
    calculation_url: String,
}

impl Shell {
    fn new(nav: Nav, viewer: &Viewer, uri: &Uri) -> Self {
        Self {
            nav,
            theme: viewer.theme,
            path: uri.path().to_owned(),
            version: crate::VERSION,
            source_url: crate::SOURCE_URL,
            case: None,
            csrf: viewer.csrf.clone(),
            account: viewer.signed_in.as_ref().map(|signed_in| AccountMenu {
                display_name: signed_in.display_name.clone(),
                tenant_name: signed_in.tenant_name.clone(),
                role: match signed_in.role {
                    Role::Owner => "Verwalten",
                    Role::Editor => "Bearbeiten",
                    Role::Viewer => "Nur lesen",
                },
                others: signed_in
                    .others
                    .iter()
                    .map(|(id, name)| (id.to_string(), name.clone()))
                    .collect(),
            }),
        }
    }

    fn with_case(mut self, case: &Case) -> Self {
        self.case = Some(CaseContext {
            label: case.label.as_str().to_owned(),
            tax_year: case.tax_year,
            overview_url: dashboard::url(case.id),
            interview_url: format!("/cases/{}/interview", case.id),
            entries_url: format!("/cases/{}/entries", case.id),
            calculation_url: calculation::url(case.id),
        });
        self
    }
}

/// The entry of the main navigation that the current page belongs to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Nav {
    Overview,
    Interview,
    Entries,
    Calculation,
    Knowledge,
    /// Signing in and setting up, which belong to no entry.
    Account,
    /// The component guide, which belongs to no entry.
    #[cfg(debug_assertions)]
    Components,
}

/// Who publishes the official texts SteuerWork links to, by the start of
/// their address. Every link to a source names its publisher; tests check
/// that each source has one here.
const PUBLISHERS: [(&str, &str); 1] =
    [("https://www.gesetze-im-internet.de/", "Gesetze im Internet")];

/// The publisher of the official text at `url`, if it is a known one.
fn publisher(url: &str) -> Option<&'static str> {
    PUBLISHERS
        .iter()
        .find(|(prefix, _)| url.starts_with(prefix))
        .map(|(_, name)| *name)
}

/// The process is up and answers requests.
async fn healthz() -> &'static str {
    "ok"
}

/// The process can serve pages: the database answers.
async fn readyz(State(state): State<AppState>) -> Response {
    match sqlx::query("SELECT 1").execute(&state.pool).await {
        Ok(_) => "ok".into_response(),
        Err(err) => {
            eprintln!("Datenbank nicht bereit: {err}");
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "Datenbank nicht erreichbar.",
            )
                .into_response()
        }
    }
}

/// Loads a case of the tenant. Anything that doesn't name such a case,
/// including a case of another tenant, is "not found".
async fn load_case(state: &Scope, case: &str) -> Result<Case, Response> {
    let Some(id) = CaseId::parse(case) else {
        return Err(not_found().await);
    };
    match crate::persistence::cases::get(&state.pool, state.tenant, id).await {
        Ok(Some(case)) => Ok(case),
        Ok(None) => Err(not_found().await),
        Err(err) => Err(database_error(&err)),
    }
}

async fn not_found() -> Response {
    (StatusCode::NOT_FOUND, "Seite nicht gefunden.").into_response()
}

fn render(page: &impl Template) -> Response {
    render_with_status(StatusCode::OK, page)
}

fn render_with_status(status: StatusCode, page: &impl Template) -> Response {
    match page.render() {
        Ok(html) => (status, Html(html)).into_response(),
        Err(_) => internal_error(),
    }
}

/// Answers a failed database call without revealing its details.
///
/// Only the message is logged. PostgreSQL puts row values into an
/// error's detail, which the message leaves out.
fn database_error(err: &sqlx::Error) -> Response {
    eprintln!("Datenbankfehler: {err}");
    internal_error()
}

fn internal_error() -> Response {
    (StatusCode::INTERNAL_SERVER_ERROR, "Interner Fehler.").into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_loopback_addresses() {
        for host in [Host::Machine, Host::Container] {
            assert!(listen_address("127.0.0.1:8080", host).is_ok());
            assert!(listen_address("[::1]:8080", host).is_ok());
            assert!(listen_address(DEFAULT_LISTEN, host).is_ok());
        }
    }

    #[test]
    fn refuses_addresses_reachable_from_the_network() {
        for text in ["0.0.0.0:8080", "[::]:8080", "192.168.1.10:8080"] {
            assert_eq!(
                listen_address(text, Host::Machine),
                Err(ListenError::NotLoopback),
                "{text}"
            );
        }
    }

    #[test]
    fn containers_may_listen_on_all_their_interfaces_only() {
        assert!(listen_address("0.0.0.0:8080", Host::Container).is_ok());
        assert!(listen_address("[::]:8080", Host::Container).is_ok());
        assert_eq!(
            listen_address("192.168.1.10:8080", Host::Container),
            Err(ListenError::NotLoopback)
        );
    }

    #[test]
    fn publishers_are_found_by_address() {
        assert_eq!(
            publisher("https://www.gesetze-im-internet.de/estg/__11.html"),
            Some("Gesetze im Internet")
        );
        assert_eq!(publisher("https://www.gesetze-im-internet.example/"), None);
        assert_eq!(publisher("http://www.gesetze-im-internet.de/estg/"), None);
    }

    #[test]
    fn every_rule_source_has_a_known_publisher() {
        for rules in crate::tax::eur::Rules::all() {
            for rule in [
                &rules.receipts_in_year,
                &rules.expenses_in_year,
                &rules.profit,
            ] {
                assert!(publisher(rule.source.url).is_some(), "{}", rule.source.url);
            }
        }
    }

    #[test]
    fn refuses_text_that_is_not_an_address() {
        for text in ["localhost:8080", "127.0.0.1"] {
            assert_eq!(
                listen_address(text, Host::Machine),
                Err(ListenError::Invalid)
            );
        }
    }
}

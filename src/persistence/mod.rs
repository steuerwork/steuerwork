//! PostgreSQL storage.
//!
//! Data that belongs to a tenant is reached only through functions that
//! take a [`TenantId`], and only this module can make one, so no caller can
//! query tenant data without first resolving whose data it is.

pub mod accounts;
pub mod cases;
pub mod eligibility;
pub mod entries;
pub mod imports;

use std::time::Duration;

use sqlx::PgPool;
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

/// The schema migrations, compiled into the binary.
pub static MIGRATOR: Migrator = sqlx::migrate!();

/// Opens a connection pool and checks that the database answers.
///
/// `url` is a PostgreSQL connection URL. A Unix socket is given as the
/// `host` parameter, which overrides the host name that the URL still
/// needs: `postgres://steuerwork@localhost/steuerwork?host=/run/postgresql`.
pub async fn connect(url: &str) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(8)
        .acquire_timeout(Duration::from_secs(5))
        .connect(url)
        .await
}

/// Brings the schema up to date.
///
/// Concurrent runs wait for each other on an advisory lock. A database
/// that has migrations this binary doesn't know, because a newer version
/// already ran against it, is refused rather than used.
pub async fn migrate(pool: &PgPool) -> Result<(), MigrateError> {
    MIGRATOR.run(pool).await
}

/// The newest schema version this binary knows.
pub fn known_schema() -> i64 {
    MIGRATOR.iter().map(|m| m.version).max().unwrap_or(0)
}

/// The newest schema version applied to the database that this binary
/// doesn't know, if any: a newer SteuerWork has migrated it, so this one
/// must not use it. A database that was never migrated has none.
pub async fn unknown_schema(pool: &PgPool) -> Result<Option<i64>, sqlx::Error> {
    let migrated: bool = sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
        .fetch_one(pool)
        .await?;
    if !migrated {
        return Ok(None);
    }
    let applied: Vec<i64> = sqlx::query_scalar("SELECT version FROM _sqlx_migrations")
        .fetch_all(pool)
        .await?;
    Ok(applied
        .into_iter()
        .filter(|version| !MIGRATOR.iter().any(|m| m.version == *version))
        .max())
}

/// A transaction that sees and writes only `tenant`'s rows: it acts as
/// the role `steuerwork_app`, which row-level security binds to the tenant
/// named in `app.tenant_id` (migration 0012). Every query for tenant data
/// runs in one, so a query that forgot its tenant condition still can't
/// reach another tenant. Both settings end with the transaction.
pub(crate) async fn scoped(
    pool: &PgPool,
    tenant: TenantId,
) -> Result<sqlx::Transaction<'static, sqlx::Postgres>, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query(
        "SELECT set_config('role', 'steuerwork_app', true), set_config('app.tenant_id', $1, true)",
    )
    .bind(tenant.to_string())
    .execute(&mut *tx)
    .await?;
    Ok(tx)
}

/// Identifies a tenant: the boundary that no data crosses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TenantId(Uuid);

impl TenantId {
    /// Reads an identifier as a form sends it, in the hyphenated form only.
    pub fn parse(text: &str) -> Option<Self> {
        let id = Uuid::try_parse(text).ok()?;
        (id.hyphenated().to_string() == text).then_some(Self(id))
    }
}

/// The hyphenated lowercase form used in forms.
impl std::fmt::Display for TenantId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.hyphenated().fmt(f)
    }
}

/// Why the tenant of a single-tenant instance can't be determined.
#[derive(Debug)]
pub enum SingleTenantError {
    Database(sqlx::Error),
    /// Single-tenant mode needs exactly one tenant; this many exist.
    NotSingle(usize),
}

impl From<sqlx::Error> for SingleTenantError {
    fn from(err: sqlx::Error) -> Self {
        Self::Database(err)
    }
}

/// The only tenant of an instance in single-tenant mode.
///
/// Until accounts exist, every request acts for this tenant. With any
/// other number of tenants it fails, so it can never pick one at random.
pub async fn single_tenant(pool: &PgPool) -> Result<TenantId, SingleTenantError> {
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM tenant")
        .fetch_all(pool)
        .await?;
    match ids.as_slice() {
        [id] => Ok(TenantId(*id)),
        _ => Err(SingleTenantError::NotSingle(ids.len())),
    }
}

/// Creates another tenant. Nothing but tests use this yet; tenant
/// administration arrives with accounts.
pub async fn create_tenant(pool: &PgPool, name: &str) -> Result<TenantId, sqlx::Error> {
    let id = sqlx::query_scalar("INSERT INTO tenant (name) VALUES ($1) RETURNING id")
        .bind(name)
        .fetch_one(pool)
        .await?;
    Ok(TenantId(id))
}

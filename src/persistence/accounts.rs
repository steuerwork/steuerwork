//! Accounts, their passwords, memberships and sessions.
//!
//! Passwords arrive here already hashed and session tokens as their
//! hashes: this module never sees a secret in the clear.

use sqlx::PgPool;
use uuid::Uuid;

use super::TenantId;
use crate::auth::{DisplayName, Username};

/// Identifies an account.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AccountId(Uuid);

/// A role within a tenant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Owner,
    Editor,
    Viewer,
}

impl Role {
    fn code(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Editor => "editor",
            Self::Viewer => "viewer",
        }
    }

    fn from_code(code: &str) -> Option<Self> {
        match code {
            "owner" => Some(Self::Owner),
            "editor" => Some(Self::Editor),
            "viewer" => Some(Self::Viewer),
            _ => None,
        }
    }
}

/// The account behind a session and the tenant it works in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedIn {
    pub account: AccountId,
    pub username: String,
    pub display_name: String,
    pub tenant: TenantId,
    pub tenant_name: String,
    pub role: Role,
    /// The account's other tenants, by name: where it can switch to.
    pub others: Vec<(TenantId, String)>,
}

/// How long a session lasts without a request.
pub const IDLE_TIMEOUT_SECONDS: i32 = 12 * 60 * 60;

/// How long a session lasts at most, however busy.
pub const ABSOLUTE_TIMEOUT_SECONDS: i32 = 14 * 24 * 60 * 60;

/// Whether any account exists, which ends the first-run setup.
pub async fn any(pool: &PgPool) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM account)")
        .fetch_one(pool)
        .await
}

/// The outcome of the first-run setup.
#[derive(Debug, PartialEq, Eq)]
pub enum SetUp {
    Yes(AccountId),
    /// An account exists already, perhaps from a setup in another tab.
    /// Nothing was written.
    AlreadyDone,
}

/// Creates the first account as owner of the instance's only tenant,
/// renamed to `tenant_name`, with the password hash `password`. The
/// tenant keeps every case it has. Refused once any account exists, also
/// when two setups race.
pub async fn set_up(
    pool: &PgPool,
    username: &Username,
    display_name: &DisplayName,
    password: &str,
    tenant_name: &str,
) -> Result<SetUp, sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("LOCK TABLE account IN EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM account)")
        .fetch_one(&mut *tx)
        .await?;
    if exists {
        return Ok(SetUp::AlreadyDone);
    }
    let tenants: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM tenant ORDER BY id LIMIT 2")
        .fetch_all(&mut *tx)
        .await?;
    let [tenant] = tenants[..] else {
        return Err(sqlx::Error::Protocol(
            "the first-run setup needs exactly one tenant".into(),
        ));
    };
    sqlx::query("UPDATE tenant SET name = $2 WHERE id = $1")
        .bind(tenant)
        .bind(tenant_name)
        .execute(&mut *tx)
        .await?;
    let account = insert(
        &mut tx,
        username,
        display_name,
        Some(password),
        TenantId(tenant),
        Role::Owner,
    )
    .await?;
    tx.commit().await?;
    Ok(SetUp::Yes(account))
}

/// Creates an account in `tenant` with `role`, with the password hash
/// `password` if there is one. Fails if the user name is taken.
pub async fn create(
    pool: &PgPool,
    username: &Username,
    display_name: &DisplayName,
    password: Option<&str>,
    tenant: TenantId,
    role: Role,
) -> Result<AccountId, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let account = insert(&mut tx, username, display_name, password, tenant, role).await?;
    tx.commit().await?;
    Ok(account)
}

async fn insert(
    tx: &mut sqlx::PgConnection,
    username: &Username,
    display_name: &DisplayName,
    password: Option<&str>,
    tenant: TenantId,
    role: Role,
) -> Result<AccountId, sqlx::Error> {
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO account (username, display_name) VALUES ($1, $2) RETURNING id",
    )
    .bind(username.as_str())
    .bind(display_name.as_str())
    .fetch_one(&mut *tx)
    .await?;
    if let Some(password) = password {
        sqlx::query(
            "INSERT INTO identity (account_id, method, secret) VALUES ($1, 'password', $2)",
        )
        .bind(id)
        .bind(password)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("INSERT INTO membership (tenant_id, account_id, role) VALUES ($1, $2, $3)")
        .bind(tenant.0)
        .bind(id)
        .bind(role.code())
        .execute(&mut *tx)
        .await?;
    Ok(AccountId(id))
}

/// The account of `username` and its password hash, if it has both.
pub async fn password(
    pool: &PgPool,
    username: &Username,
) -> Result<Option<(AccountId, String)>, sqlx::Error> {
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT a.id, i.secret FROM account a \
         JOIN identity i ON i.account_id = a.id AND i.method = 'password' \
         WHERE a.username = $1",
    )
    .bind(username.as_str())
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(id, secret)| (AccountId(id), secret)))
}

/// Sets the password hash of `username` and ends all its sessions.
/// `false` if there is no such account.
pub async fn set_password(
    pool: &PgPool,
    username: &Username,
    password: &str,
) -> Result<bool, sqlx::Error> {
    let id: Option<Uuid> = sqlx::query_scalar("SELECT id FROM account WHERE username = $1")
        .bind(username.as_str())
        .fetch_optional(pool)
        .await?;
    match id {
        Some(id) => {
            set_password_of(pool, AccountId(id), password).await?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// The password hash of `account`, if it has a password.
pub async fn password_of(pool: &PgPool, account: AccountId) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT secret FROM identity WHERE account_id = $1 AND method = 'password'")
        .bind(account.0)
        .fetch_optional(pool)
        .await
}

/// Sets the password hash of `account` and ends all its sessions.
pub async fn set_password_of(
    pool: &PgPool,
    account: AccountId,
    password: &str,
) -> Result<(), sqlx::Error> {
    let id = account.0;
    let mut tx = pool.begin().await?;
    sqlx::query(
        "INSERT INTO identity (account_id, method, secret) VALUES ($1, 'password', $2) \
         ON CONFLICT (account_id) WHERE method = 'password' DO UPDATE SET secret = EXCLUDED.secret",
    )
    .bind(id)
    .bind(password)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM session WHERE account_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Stores a session for `account` under `token_hash`, working in the
/// account's oldest membership. `false` if the account belongs to no
/// tenant.
pub async fn start_session(
    pool: &PgPool,
    account: AccountId,
    token_hash: &[u8; 32],
) -> Result<bool, sqlx::Error> {
    let inserted = sqlx::query(
        "INSERT INTO session (token_hash, account_id, tenant_id) \
         SELECT $1, account_id, tenant_id FROM membership WHERE account_id = $2 \
         ORDER BY created_at, tenant_id LIMIT 1",
    )
    .bind(&token_hash[..])
    .bind(account.0)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(inserted == 1)
}

/// The session stored under `token_hash`, unless it has expired. Marks it
/// as used, at most once a minute so reading pages doesn't write each time.
pub async fn session(
    pool: &PgPool,
    token_hash: &[u8; 32],
) -> Result<Option<SignedIn>, sqlx::Error> {
    let row: Option<(Uuid, String, String, Uuid, String, String)> = sqlx::query_as(
        "WITH live AS ( \
             UPDATE session SET last_seen_at = now() \
             WHERE token_hash = $1 \
                 AND last_seen_at > now() - $2 * interval '1 second' \
                 AND created_at > now() - $3 * interval '1 second' \
                 AND last_seen_at < now() - interval '1 minute' \
             RETURNING token_hash \
         ) \
         SELECT a.id, a.username, a.display_name, t.id, t.name, m.role \
         FROM session s \
         JOIN account a ON a.id = s.account_id \
         JOIN membership m ON m.account_id = s.account_id AND m.tenant_id = s.tenant_id \
         JOIN tenant t ON t.id = s.tenant_id \
         WHERE s.token_hash = $1 \
             AND s.last_seen_at > now() - $2 * interval '1 second' \
             AND s.created_at > now() - $3 * interval '1 second'",
    )
    .bind(&token_hash[..])
    .bind(IDLE_TIMEOUT_SECONDS)
    .bind(ABSOLUTE_TIMEOUT_SECONDS)
    .fetch_optional(pool)
    .await?;
    let Some((account, username, display_name, tenant, tenant_name, role)) = row else {
        return Ok(None);
    };
    let others: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT t.id, t.name FROM membership m JOIN tenant t ON t.id = m.tenant_id \
         WHERE m.account_id = $1 AND m.tenant_id <> $2 ORDER BY t.name, t.id",
    )
    .bind(account)
    .bind(tenant)
    .fetch_all(pool)
    .await?;
    Ok(Some(SignedIn {
        account: AccountId(account),
        username,
        display_name,
        tenant: TenantId(tenant),
        tenant_name,
        role: Role::from_code(&role)
            .ok_or_else(|| sqlx::Error::Decode(format!("unknown role {role:?}").into()))?,
        others: others
            .into_iter()
            .map(|(id, name)| (TenantId(id), name))
            .collect(),
    }))
}

/// Adds `account` to `tenant` with `role`. Inviting arrives with the
/// administration; until then only tests and the server use this.
pub async fn add_member(
    pool: &PgPool,
    tenant: TenantId,
    account: AccountId,
    role: Role,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO membership (tenant_id, account_id, role) VALUES ($1, $2, $3)")
        .bind(tenant.0)
        .bind(account.0)
        .bind(role.code())
        .execute(pool)
        .await?;
    Ok(())
}

/// Lets the session stored under `token_hash` work in `tenant` from now
/// on. `false`, and nothing changed, unless its account is a member there.
pub async fn switch_tenant(
    pool: &PgPool,
    token_hash: &[u8; 32],
    tenant: TenantId,
) -> Result<bool, sqlx::Error> {
    let updated = sqlx::query(
        "UPDATE session s SET tenant_id = $2 \
         WHERE s.token_hash = $1 \
             AND EXISTS (SELECT 1 FROM membership m WHERE m.account_id = s.account_id AND m.tenant_id = $2)",
    )
    .bind(&token_hash[..])
    .bind(tenant.0)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(updated == 1)
}

/// Ends the session stored under `token_hash`, if there is one.
pub async fn end_session(pool: &PgPool, token_hash: &[u8; 32]) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM session WHERE token_hash = $1")
        .bind(&token_hash[..])
        .execute(pool)
        .await?;
    Ok(())
}

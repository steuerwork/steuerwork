//! Tax cases of one tenant.

use sqlx::PgPool;
use uuid::Uuid;

use super::TenantId;
use crate::domain::case::CaseLabel;
use crate::domain::period::TaxYear;

/// Identifies a tax case within its tenant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaseId(Uuid);

impl CaseId {
    /// Reads an identifier as it appears in a URL. Anything that is not a
    /// UUID in its usual hyphenated form names no case.
    pub fn parse(text: &str) -> Option<Self> {
        // Uuid::try_parse also accepts other forms; one spelling per case
        // keeps URLs canonical.
        let id = Uuid::try_parse(text).ok()?;
        (id.hyphenated().to_string() == text).then_some(Self(id))
    }

    pub(super) fn uuid(self) -> Uuid {
        self.0
    }
}

/// The hyphenated lowercase form used in URLs.
impl std::fmt::Display for CaseId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.hyphenated().fmt(f)
    }
}

/// A tax case as stored.
#[derive(Debug, PartialEq, Eq)]
pub struct Case {
    pub id: CaseId,
    pub label: CaseLabel,
    /// `None` only for cases stored before the year was asked for.
    pub tax_year: Option<TaxYear>,
}

/// All cases of a tenant, oldest first.
pub async fn list(pool: &PgPool, tenant: TenantId) -> Result<Vec<Case>, sqlx::Error> {
    let mut tx = super::scoped(pool, tenant).await?;
    let rows: Vec<(Uuid, String, Option<i16>)> =
        sqlx::query_as("SELECT id, label, tax_year FROM tax_case WHERE tenant_id = $1 ORDER BY id")
            .bind(tenant.0)
            .fetch_all(&mut *tx)
            .await?;
    tx.commit().await?;
    rows.into_iter().map(decode).collect()
}

/// One case of a tenant. A case of another tenant is `None`, exactly like
/// one that doesn't exist.
pub async fn get(pool: &PgPool, tenant: TenantId, id: CaseId) -> Result<Option<Case>, sqlx::Error> {
    let mut tx = super::scoped(pool, tenant).await?;
    let row: Option<(Uuid, String, Option<i16>)> =
        sqlx::query_as("SELECT id, label, tax_year FROM tax_case WHERE tenant_id = $1 AND id = $2")
            .bind(tenant.0)
            .bind(id.0)
            .fetch_optional(&mut *tx)
            .await?;
    tx.commit().await?;
    row.map(decode).transpose()
}

fn decode((id, label, tax_year): (Uuid, String, Option<i16>)) -> Result<Case, sqlx::Error> {
    let label = CaseLabel::parse(&label)
        .map_err(|err| invalid(format!("stored case label is invalid: {err:?}")))?;
    let tax_year = tax_year
        .map(|year| TaxYear::new(year.into()))
        .transpose()
        .map_err(|err| invalid(format!("stored tax year is invalid: {err:?}")))?;
    Ok(Case {
        id: CaseId(id),
        label,
        tax_year,
    })
}

fn invalid(message: String) -> sqlx::Error {
    sqlx::Error::Decode(message.into())
}

/// Stores a new case for a tenant.
pub async fn create(
    pool: &PgPool,
    tenant: TenantId,
    label: &CaseLabel,
    tax_year: TaxYear,
) -> Result<CaseId, sqlx::Error> {
    let mut tx = super::scoped(pool, tenant).await?;
    let year = i16::try_from(tax_year.get()).expect("a four-digit year fits into smallint");
    let id = sqlx::query_scalar(
        "INSERT INTO tax_case (tenant_id, label, tax_year) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(tenant.0)
    .bind(label.as_str())
    .bind(year)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(CaseId(id))
}

//! Tax cases of one tenant.

use sqlx::PgPool;
use uuid::Uuid;

use super::TenantId;
use crate::domain::case::CaseLabel;
use crate::domain::period::TaxYear;

/// Identifies a tax case within its tenant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaseId(Uuid);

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
    let rows: Vec<(Uuid, String, Option<i16>)> =
        sqlx::query_as("SELECT id, label, tax_year FROM tax_case WHERE tenant_id = $1 ORDER BY id")
            .bind(tenant.0)
            .fetch_all(pool)
            .await?;
    rows.into_iter().map(decode).collect()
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
    let year = i16::try_from(tax_year.get()).expect("a four-digit year fits into smallint");
    let id = sqlx::query_scalar(
        "INSERT INTO tax_case (tenant_id, label, tax_year) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(tenant.0)
    .bind(label.as_str())
    .bind(year)
    .fetch_one(pool)
    .await?;
    Ok(CaseId(id))
}

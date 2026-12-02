//! Tax cases of one tenant.

use sqlx::PgPool;
use uuid::Uuid;

use super::TenantId;
use crate::domain::case::CaseLabel;

/// Identifies a tax case within its tenant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaseId(Uuid);

/// A tax case as stored.
#[derive(Debug, PartialEq, Eq)]
pub struct Case {
    pub id: CaseId,
    pub label: CaseLabel,
}

/// All cases of a tenant, oldest first.
pub async fn list(pool: &PgPool, tenant: TenantId) -> Result<Vec<Case>, sqlx::Error> {
    let rows: Vec<(Uuid, String)> =
        sqlx::query_as("SELECT id, label FROM tax_case WHERE tenant_id = $1 ORDER BY id")
            .bind(tenant.0)
            .fetch_all(pool)
            .await?;
    rows.into_iter()
        .map(|(id, label)| {
            let label = CaseLabel::parse(&label).map_err(|err| {
                sqlx::Error::Decode(format!("stored case label is invalid: {err:?}").into())
            })?;
            Ok(Case {
                id: CaseId(id),
                label,
            })
        })
        .collect()
}

/// Stores a new case for a tenant.
pub async fn create(
    pool: &PgPool,
    tenant: TenantId,
    label: &CaseLabel,
) -> Result<CaseId, sqlx::Error> {
    let id =
        sqlx::query_scalar("INSERT INTO tax_case (tenant_id, label) VALUES ($1, $2) RETURNING id")
            .bind(tenant.0)
            .bind(label.as_str())
            .fetch_one(pool)
            .await?;
    Ok(CaseId(id))
}

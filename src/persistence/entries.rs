//! Recorded receipts and expenses of a case, with all their versions.
//!
//! Nothing here overwrites: a correction or a cancellation adds a version
//! and only the latest version of an entry counts. Each change names the
//! version it was based on, and is refused if that is no longer the
//! latest, so two tabs cannot silently undo each other's corrections.

use jiff::Timestamp;
use jiff::civil::Date;
use sqlx::PgPool;
use uuid::Uuid;

use super::TenantId;
use super::cases::CaseId;
use crate::domain::entry::{Description, Entry, EntryKind, PaymentAmount, Reference};
use crate::domain::money::Eur;

/// Identifies an entry within its tenant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EntryId(Uuid);

impl EntryId {
    /// Reads an identifier as it appears in a URL or form, in the usual
    /// hyphenated form only.
    pub fn parse(text: &str) -> Option<Self> {
        let id = Uuid::try_parse(text).ok()?;
        (id.hyphenated().to_string() == text).then_some(Self(id))
    }
}

/// The hyphenated lowercase form used in URLs and forms.
impl std::fmt::Display for EntryId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.hyphenated().fmt(f)
    }
}

/// One version of an entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    /// 1 for the entry as first recorded, counting up without gaps.
    pub number: i32,
    pub entry: Entry,
    /// Cancelled entries no longer count.
    pub cancelled: bool,
}

/// An entry with its latest version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Current {
    pub id: EntryId,
    pub version: Version,
}

/// Whether a new entry was stored.
#[derive(Debug, PartialEq, Eq)]
pub enum Created {
    Yes,
    /// An entry with this id exists already, for example because the same
    /// form was sent twice. Nothing was written.
    AlreadyExists,
}

/// Whether a change to an entry was stored.
#[derive(Debug, PartialEq, Eq)]
pub enum Saved {
    Yes,
    /// The version the change was based on is not the latest one any
    /// more, or the entry doesn't exist in this case. Nothing was written.
    Conflict,
}

/// A fresh id for a new entry, to be used when it is stored.
pub async fn new_id(pool: &PgPool) -> Result<EntryId, sqlx::Error> {
    let id = sqlx::query_scalar("SELECT uuidv7()")
        .fetch_one(pool)
        .await?;
    Ok(EntryId(id))
}

/// `count` fresh ids for new entries, such as the empty rows of a table.
pub async fn new_ids(pool: &PgPool, count: usize) -> Result<Vec<EntryId>, sqlx::Error> {
    let count = i32::try_from(count).map_err(|_| sqlx::Error::Protocol("too many ids".into()))?;
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT uuidv7() FROM generate_series(1, $1)")
        .bind(count)
        .fetch_all(pool)
        .await?;
    Ok(ids.into_iter().map(EntryId).collect())
}

/// Every entry of a case in its latest version, by payment date. Entries
/// of another tenant's case are never included.
pub async fn list(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
) -> Result<Vec<Current>, sqlx::Error> {
    let mut tx = super::scoped(pool, tenant).await?;
    let current = list_in(&mut *tx, tenant, case).await?;
    tx.commit().await?;
    Ok(current)
}

/// [`list`] within a transaction that [`super::scoped`] opened.
pub(super) async fn list_in(
    executor: impl sqlx::PgExecutor<'_>,
    tenant: TenantId,
    case: CaseId,
) -> Result<Vec<Current>, sqlx::Error> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT * FROM ( \
             SELECT DISTINCT ON (v.entry_id) v.entry_id, v.version, v.kind, \
                 to_char(v.paid_on, 'YYYY-MM-DD'), v.amount_cents, v.description, v.cancelled, v.reference \
             FROM entry e JOIN entry_version v \
                 ON v.tenant_id = e.tenant_id AND v.entry_id = e.id \
             WHERE e.tenant_id = $1 AND e.case_id = $2 \
             ORDER BY v.entry_id, v.version DESC \
         ) latest ORDER BY 4, 1",
    )
    .bind(tenant.0)
    .bind(case.uuid())
    .fetch_all(executor)
    .await?;
    rows.into_iter()
        .map(|row| {
            let id = EntryId(row.0);
            Ok(Current {
                id,
                version: decode(row)?,
            })
        })
        .collect()
}

/// All versions of one entry of a case, oldest first. `None` if the case
/// has no such entry, which includes an entry of another tenant.
pub async fn history(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
    id: EntryId,
) -> Result<Option<Vec<Version>>, sqlx::Error> {
    let mut tx = super::scoped(pool, tenant).await?;
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT v.entry_id, v.version, v.kind, to_char(v.paid_on, 'YYYY-MM-DD'), \
             v.amount_cents, v.description, v.cancelled, v.reference \
         FROM entry e JOIN entry_version v \
             ON v.tenant_id = e.tenant_id AND v.entry_id = e.id \
         WHERE e.tenant_id = $1 AND e.case_id = $2 AND e.id = $3 \
         ORDER BY v.version",
    )
    .bind(tenant.0)
    .bind(case.uuid())
    .bind(id.0)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    if rows.is_empty() {
        return Ok(None);
    }
    rows.into_iter()
        .map(decode)
        .collect::<Result<_, _>>()
        .map(Some)
}

/// One version of an entry with the time it was stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorded {
    pub version: Version,
    pub recorded_at: Timestamp,
}

/// An entry with every version, oldest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct History {
    pub id: EntryId,
    /// Never empty.
    pub versions: Vec<Recorded>,
}

impl History {
    /// The entry in its latest version, the one that counts.
    pub fn current(&self) -> Option<Current> {
        self.versions.last().map(|latest| Current {
            id: self.id,
            version: latest.version.clone(),
        })
    }
}

/// Every entry of a case with all its versions, in the order of [`list`]:
/// by the payment date of the latest version. Read in one query, so the
/// versions and the latest state always agree. Entries of another
/// tenant's case are never included.
pub async fn histories(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
) -> Result<Vec<History>, sqlx::Error> {
    let mut tx = super::scoped(pool, tenant).await?;
    let rows: Vec<RecordedRow> = sqlx::query_as(
        "SELECT v.entry_id, v.version, v.kind, to_char(v.paid_on, 'YYYY-MM-DD'), \
             v.amount_cents, v.description, v.cancelled, v.reference, \
             to_char(v.recorded_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') \
         FROM entry e JOIN entry_version v \
             ON v.tenant_id = e.tenant_id AND v.entry_id = e.id \
         WHERE e.tenant_id = $1 AND e.case_id = $2 \
         ORDER BY v.entry_id, v.version",
    )
    .bind(tenant.0)
    .bind(case.uuid())
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let mut histories: Vec<History> = Vec::new();
    for (id, number, kind, paid_on, cents, description, cancelled, reference, recorded_at) in rows {
        let recorded = Recorded {
            version: decode((
                id,
                number,
                kind,
                paid_on,
                cents,
                description,
                cancelled,
                reference,
            ))?,
            recorded_at: recorded_at
                .parse()
                .map_err(|err| invalid(format!("stored time is invalid: {err}")))?,
        };
        match histories.last_mut() {
            Some(history) if history.id.0 == id => history.versions.push(recorded),
            _ => histories.push(History {
                id: EntryId(id),
                versions: vec![recorded],
            }),
        }
    }
    histories.sort_by_cached_key(|history| {
        let paid_on = history
            .versions
            .last()
            .map(|latest| latest.version.entry.paid_on);
        (paid_on, history.id.0)
    });
    Ok(histories)
}

/// Stores a new entry under `id`, which must come from [`new_id`]. If an
/// entry with that id exists already, nothing is stored, so sending the
/// same form twice records the payment once.
pub async fn create(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
    id: EntryId,
    entry: &Entry,
) -> Result<Created, sqlx::Error> {
    let mut tx = super::scoped(pool, tenant).await?;
    let inserted = sqlx::query(
        "INSERT INTO entry (tenant_id, case_id, id) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
    )
    .bind(tenant.0)
    .bind(case.uuid())
    .bind(id.0)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if inserted == 0 {
        return Ok(Created::AlreadyExists);
    }
    insert_version(&mut tx, tenant, id, 1, entry, false).await?;
    tx.commit().await?;
    Ok(Created::Yes)
}

/// A change to a saved entry from the entry table, based on the version
/// the table showed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// New values for the entry.
    Correct {
        id: EntryId,
        based_on: i32,
        entry: Entry,
    },
    /// Cancels the entry, keeping its values.
    Cancel { id: EntryId, based_on: i32 },
}

impl Change {
    fn id(&self) -> EntryId {
        match self {
            Self::Correct { id, .. } | Self::Cancel { id, .. } => *id,
        }
    }

    fn based_on(&self) -> i32 {
        match self {
            Self::Correct { based_on, .. } | Self::Cancel { based_on, .. } => *based_on,
        }
    }
}

/// Whether the entry table was stored.
#[derive(Debug, PartialEq, Eq)]
pub enum TableSaved {
    /// Everything is stored now; what an earlier sending of the same table
    /// stored already was not stored again.
    Yes,
    /// These saved entries were changed elsewhere since the table showed
    /// them, to something else than this table asks for. Nothing was
    /// written.
    Changed(Vec<EntryId>),
    /// A new row's id exists already with other values or in another
    /// case. Nothing was written.
    Taken,
}

/// Stores what the entry table asks for, all together or not at all: new
/// entries, each under an id from [`new_ids`], and changes to saved ones,
/// each only if the entry is still at the version the table showed.
///
/// Sending the same table twice stores it once: a new entry that exists
/// with the same first version, and a change that the entry shows
/// already, are left as they are.
pub async fn save_table(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
    new: &[(EntryId, Entry)],
    changes: &[Change],
) -> Result<TableSaved, sqlx::Error> {
    let mut tx = super::scoped(pool, tenant).await?;
    // One table at a time per case, so two tabs can't interleave.
    sqlx::query("SELECT 1 FROM tax_case WHERE tenant_id = $1 AND id = $2 FOR UPDATE")
        .bind(tenant.0)
        .bind(case.uuid())
        .fetch_one(&mut *tx)
        .await?;

    let mut changed = Vec::new();
    let mut to_apply = Vec::new();
    for change in changes {
        let Some(latest) = latest_version(&mut tx, tenant, case, change.id()).await? else {
            changed.push(change.id());
            continue;
        };
        let applied_already = match change {
            Change::Correct { entry, .. } => !latest.cancelled && latest.entry == *entry,
            Change::Cancel { .. } => latest.cancelled,
        };
        if latest.number == change.based_on() && !applied_already {
            to_apply.push((change, latest));
        } else if !applied_already {
            changed.push(change.id());
        }
    }
    if !changed.is_empty() {
        return Ok(TableSaved::Changed(changed));
    }

    let ids: Vec<Uuid> = new.iter().map(|(id, _)| id.0).collect();
    let distinct: std::collections::HashSet<&Uuid> = ids.iter().collect();
    if distinct.len() != ids.len() {
        return Ok(TableSaved::Taken);
    }
    let inserted: Vec<Uuid> = sqlx::query_scalar(
        "INSERT INTO entry (tenant_id, case_id, id) \
         SELECT $1, $2, id FROM unnest($3::uuid[]) AS id ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(tenant.0)
    .bind(case.uuid())
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?;
    let mut fresh = Vec::with_capacity(inserted.len());
    for (id, entry) in new {
        if inserted.contains(&id.0) {
            fresh.push((*id, entry));
            continue;
        }
        // Not inserted: stored before, by this table if with these values.
        let first: Option<Row> = sqlx::query_as(
            "SELECT v.entry_id, v.version, v.kind, to_char(v.paid_on, 'YYYY-MM-DD'), \
                 v.amount_cents, v.description, v.cancelled, v.reference \
             FROM entry e JOIN entry_version v \
                 ON v.tenant_id = e.tenant_id AND v.entry_id = e.id AND v.version = 1 \
             WHERE e.tenant_id = $1 AND e.case_id = $2 AND e.id = $3",
        )
        .bind(tenant.0)
        .bind(case.uuid())
        .bind(id.0)
        .fetch_optional(&mut *tx)
        .await?;
        match first.map(decode).transpose()? {
            Some(version) if version.entry == *entry => {}
            _ => return Ok(TableSaved::Taken),
        }
    }
    insert_first_versions(&mut tx, tenant, &fresh).await?;
    for (change, latest) in to_apply {
        let (entry, cancelled) = match change {
            Change::Correct { entry, .. } => (entry, false),
            Change::Cancel { .. } => (&latest.entry, true),
        };
        insert_version(
            &mut tx,
            tenant,
            change.id(),
            latest.number + 1,
            entry,
            cancelled,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(TableSaved::Yes)
}

/// The latest version of an entry of the case, locking the entry until
/// the transaction ends.
async fn latest_version(
    tx: &mut sqlx::PgConnection,
    tenant: TenantId,
    case: CaseId,
    id: EntryId,
) -> Result<Option<Version>, sqlx::Error> {
    let locked: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM entry WHERE tenant_id = $1 AND case_id = $2 AND id = $3 FOR UPDATE",
    )
    .bind(tenant.0)
    .bind(case.uuid())
    .bind(id.0)
    .fetch_optional(&mut *tx)
    .await?;
    if locked.is_none() {
        return Ok(None);
    }
    let row: Row = sqlx::query_as(
        "SELECT entry_id, version, kind, to_char(paid_on, 'YYYY-MM-DD'), amount_cents, \
             description, cancelled, reference \
         FROM entry_version WHERE tenant_id = $1 AND entry_id = $2 \
         ORDER BY version DESC LIMIT 1",
    )
    .bind(tenant.0)
    .bind(id.0)
    .fetch_one(&mut *tx)
    .await?;
    decode(row).map(Some)
}

async fn insert_first_versions(
    tx: &mut sqlx::PgConnection,
    tenant: TenantId,
    new: &[(EntryId, &Entry)],
) -> Result<(), sqlx::Error> {
    if new.is_empty() {
        return Ok(());
    }
    let ids: Vec<Uuid> = new.iter().map(|(id, _)| id.0).collect();
    let kinds: Vec<&str> = new.iter().map(|(_, entry)| kind_code(entry.kind)).collect();
    let days: Vec<String> = new
        .iter()
        .map(|(_, entry)| entry.paid_on.to_string())
        .collect();
    let cents: Vec<i64> = new
        .iter()
        .map(|(_, entry)| entry.amount.get().cents())
        .collect();
    let descriptions: Vec<Option<&str>> = new
        .iter()
        .map(|(_, entry)| entry.description.as_ref().map(Description::as_str))
        .collect();
    let references: Vec<Option<&str>> = new
        .iter()
        .map(|(_, entry)| entry.reference.as_ref().map(Reference::as_str))
        .collect();
    sqlx::query(
        "INSERT INTO entry_version \
             (tenant_id, entry_id, version, kind, paid_on, amount_cents, description, reference) \
         SELECT $1, id, 1, kind, paid_on::date, amount_cents, description, reference \
         FROM unnest($2::uuid[], $3::text[], $4::text[], $5::bigint[], $6::text[], $7::text[]) \
             AS r (id, kind, paid_on, amount_cents, description, reference)",
    )
    .bind(tenant.0)
    .bind(&ids)
    .bind(kinds)
    .bind(days)
    .bind(cents)
    .bind(descriptions)
    .bind(references)
    .execute(tx)
    .await?;
    Ok(())
}

/// Stores `entry` as the next version, if `based_on` is still the latest
/// version of that entry in this case.
pub async fn correct(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
    id: EntryId,
    based_on: i32,
    entry: &Entry,
) -> Result<Saved, sqlx::Error> {
    add_version(pool, tenant, case, id, based_on, entry, false).await
}

/// Cancels an entry by adding a version that repeats `entry`, the content
/// of version `based_on`, marked as cancelled; only if that is still the
/// latest version.
pub async fn cancel(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
    id: EntryId,
    based_on: i32,
    entry: &Entry,
) -> Result<Saved, sqlx::Error> {
    add_version(pool, tenant, case, id, based_on, entry, true).await
}

async fn add_version(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
    id: EntryId,
    based_on: i32,
    entry: &Entry,
    cancelled: bool,
) -> Result<Saved, sqlx::Error> {
    let Some(next) = based_on.checked_add(1) else {
        return Ok(Saved::Conflict);
    };
    let mut tx = super::scoped(pool, tenant).await?;
    // Locks the entry, so concurrent changes based on the same version
    // queue up here and all but the first find a newer version.
    let latest: Option<Option<i32>> = sqlx::query_scalar(
        "SELECT (SELECT max(version) FROM entry_version v \
                 WHERE v.tenant_id = e.tenant_id AND v.entry_id = e.id) \
         FROM entry e WHERE e.tenant_id = $1 AND e.case_id = $2 AND e.id = $3 \
         FOR UPDATE",
    )
    .bind(tenant.0)
    .bind(case.uuid())
    .bind(id.0)
    .fetch_optional(&mut *tx)
    .await?;
    if latest != Some(Some(based_on)) {
        return Ok(Saved::Conflict);
    }
    insert_version(&mut tx, tenant, id, next, entry, cancelled).await?;
    tx.commit().await?;
    Ok(Saved::Yes)
}

async fn insert_version(
    tx: &mut sqlx::PgConnection,
    tenant: TenantId,
    id: EntryId,
    version: i32,
    entry: &Entry,
    cancelled: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO entry_version \
             (tenant_id, entry_id, version, kind, paid_on, amount_cents, description, cancelled, \
              reference) \
         VALUES ($1, $2, $3, $4, $5::date, $6, $7, $8, $9)",
    )
    .bind(tenant.0)
    .bind(id.0)
    .bind(version)
    .bind(kind_code(entry.kind))
    .bind(entry.paid_on.to_string())
    .bind(entry.amount.get().cents())
    .bind(entry.description.as_ref().map(Description::as_str))
    .bind(cancelled)
    .bind(entry.reference.as_ref().map(Reference::as_str))
    .execute(tx)
    .await?;
    Ok(())
}

pub(super) fn kind_code(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Receipt => "receipt",
        EntryKind::Expense => "expense",
    }
}

/// entry_id, version, kind, paid_on as ISO text, amount_cents,
/// description, cancelled, reference.
pub(super) type Row = (
    Uuid,
    i32,
    String,
    String,
    i64,
    Option<String>,
    bool,
    Option<String>,
);

/// A [`Row`] with the time the version was stored, as ISO 8601 in UTC.
type RecordedRow = (
    Uuid,
    i32,
    String,
    String,
    i64,
    Option<String>,
    bool,
    Option<String>,
    String,
);

pub(super) fn decode(
    (_, number, kind, paid_on, cents, description, cancelled, reference): Row,
) -> Result<Version, sqlx::Error> {
    let kind = match kind.as_str() {
        "receipt" => EntryKind::Receipt,
        "expense" => EntryKind::Expense,
        other => return Err(invalid(format!("unknown entry kind {other:?}"))),
    };
    let paid_on: Date = paid_on
        .parse()
        .map_err(|err| invalid(format!("stored payment date is invalid: {err}")))?;
    let amount = PaymentAmount::new(Eur::from_cents(cents))
        .map_err(|err| invalid(format!("stored amount is invalid: {err:?}")))?;
    let description = description
        .as_deref()
        .map(Description::parse)
        .transpose()
        .map_err(|err| invalid(format!("stored description is invalid: {err:?}")))?;
    let reference = Reference::parse_optional(reference.as_deref().unwrap_or_default())
        .map_err(|err| invalid(format!("stored reference is invalid: {err:?}")))?;
    Ok(Version {
        number,
        entry: Entry {
            reference,
            kind,
            paid_on,
            amount,
            description,
        },
        cancelled,
    })
}

fn invalid(message: String) -> sqlx::Error {
    sqlx::Error::Decode(message.into())
}

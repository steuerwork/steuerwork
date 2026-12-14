//! Import batches: payments taken over from a pasted table or an
//! uploaded file in one go.
//!
//! A batch is stored in one transaction with all its entries, or not at
//! all. Its id is handed out with the import form, so sending the same
//! form twice stores it once. Before anything is written, the case is
//! locked and its entries are read again, so the rows to store are chosen
//! against what is stored at that moment rather than at the preview.

use sqlx::PgPool;
use uuid::Uuid;

use super::TenantId;
use super::cases::CaseId;
use super::entries::{self, Current, Row, decode, kind_code};
use crate::domain::entry::{Description, Entry, Reference};
use crate::import::file::{FileName, SourceFile};

/// Identifies an import batch within its tenant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatchId(Uuid);

impl BatchId {
    /// Reads an identifier as it appears in a URL or form, in the usual
    /// hyphenated form only.
    pub fn parse(text: &str) -> Option<Self> {
        let id = Uuid::try_parse(text).ok()?;
        (id.hyphenated().to_string() == text).then_some(Self(id))
    }
}

/// The hyphenated lowercase form used in URLs and forms.
impl std::fmt::Display for BatchId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.hyphenated().fmt(f)
    }
}

/// Where the rows of a batch came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Paste,
    Csv(SourceFile),
    /// A LibreOffice Calc file.
    Ods(SourceFile),
}

impl Source {
    fn code(&self) -> &'static str {
        match self {
            Self::Paste => "paste",
            Self::Csv(_) => "csv",
            Self::Ods(_) => "ods",
        }
    }

    /// The uploaded file, if the rows came from one.
    pub fn file(&self) -> Option<&SourceFile> {
        match self {
            Self::Paste => None,
            Self::Csv(file) | Self::Ods(file) => Some(file),
        }
    }
}

/// A batch about to be stored.
#[derive(Debug)]
pub struct NewBatch<'a> {
    pub id: BatchId,
    pub source: Source,
    /// See [`crate::import::table::Table::content_hash`].
    pub content_sha256: [u8; 32],
    /// How the table was read, as names and text values (see
    /// [`crate::import::mapping::Mapping::record`]).
    pub mapping: &'a [(&'static str, String)],
}

/// One payment to store, with the source line its row starts on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Imported {
    pub line: usize,
    pub entry: Entry,
}

/// Whether a batch was stored.
#[derive(Debug, PartialEq, Eq)]
pub enum Stored {
    /// The batch and this many entries.
    Yes(usize),
    /// This case has a batch with this id already, because the same form
    /// was sent twice. Nothing was written.
    AlreadyStored,
    /// Another case of the tenant has a batch with this id. Nothing was
    /// written.
    OtherCase,
    /// The rows to store could not be chosen any more as they were shown,
    /// because the case's entries changed. Nothing was written.
    Changed,
}

/// A stored batch with its entries as they were imported, in source
/// order.
#[derive(Debug, PartialEq, Eq)]
pub struct Batch {
    pub id: BatchId,
    pub source: Source,
    pub entries: Vec<Imported>,
}

/// A fresh id for a new batch, to be used when it is stored.
pub async fn new_id(pool: &PgPool) -> Result<BatchId, sqlx::Error> {
    let id = sqlx::query_scalar("SELECT uuidv7()")
        .fetch_one(pool)
        .await?;
    Ok(BatchId(id))
}

/// Stores `batch` with the entries that `choose` picks given the entries
/// of the case as they are at this moment (their latest versions). If
/// `choose` returns `None` or no entries, nothing is stored and the
/// result is [`Stored::Changed`].
///
/// The case stays locked until the transaction ends, so no other import
/// and no new entry can come in between. A correction of an existing
/// entry doesn't take that lock.
pub async fn store(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
    batch: &NewBatch<'_>,
    choose: impl FnOnce(&[Current]) -> Option<Vec<Imported>>,
) -> Result<Stored, sqlx::Error> {
    let mut tx = super::scoped(pool, tenant).await?;
    // Entries reference their case, so adding one takes a key-share lock
    // on its row, which conflicts with this one.
    sqlx::query("SELECT 1 FROM tax_case WHERE tenant_id = $1 AND id = $2 FOR UPDATE")
        .bind(tenant.0)
        .bind(case.uuid())
        .fetch_one(&mut *tx)
        .await?;
    let stored_in: Option<Uuid> =
        sqlx::query_scalar("SELECT case_id FROM import_batch WHERE tenant_id = $1 AND id = $2")
            .bind(tenant.0)
            .bind(batch.id.0)
            .fetch_optional(&mut *tx)
            .await?;
    match stored_in {
        Some(stored) if stored == case.uuid() => return Ok(Stored::AlreadyStored),
        Some(_) => return Ok(Stored::OtherCase),
        None => {}
    }
    let current = entries::list_in(&mut *tx, tenant, case).await?;
    let rows = match choose(&current) {
        Some(rows) if !rows.is_empty() => rows,
        _ => return Ok(Stored::Changed),
    };
    let (names, values): (Vec<&str>, Vec<&str>) = batch
        .mapping
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .unzip();
    sqlx::query(
        "INSERT INTO import_batch \
             (tenant_id, case_id, id, source, content_sha256, mapping, file_name, file_sha256) \
         VALUES ($1, $2, $3, $4, $5, jsonb_object($6::text[], $7::text[]), $8, $9)",
    )
    .bind(tenant.0)
    .bind(case.uuid())
    .bind(batch.id.0)
    .bind(batch.source.code())
    .bind(&batch.content_sha256[..])
    .bind(names)
    .bind(values)
    .bind(batch.source.file().map(|file| file.name.as_str()))
    .bind(batch.source.file().map(|file| &file.sha256[..]))
    .execute(&mut *tx)
    .await?;
    let mut lines = Vec::with_capacity(rows.len());
    let mut kinds = Vec::with_capacity(rows.len());
    let mut days = Vec::with_capacity(rows.len());
    let mut cents = Vec::with_capacity(rows.len());
    let mut descriptions = Vec::with_capacity(rows.len());
    let mut references = Vec::with_capacity(rows.len());
    for row in &rows {
        let line = i32::try_from(row.line)
            .map_err(|_| sqlx::Error::Protocol("source line out of range".into()))?;
        lines.push(line);
        kinds.push(kind_code(row.entry.kind));
        days.push(row.entry.paid_on.to_string());
        cents.push(row.entry.amount.get().cents());
        descriptions.push(row.entry.description.as_ref().map(Description::as_str));
        references.push(row.entry.reference.as_ref().map(Reference::as_str));
    }
    // One statement for all rows: each gets an entry with a fresh id and
    // its first version, matched up by the source line.
    sqlx::query(
        "WITH row AS ( \
             SELECT * FROM unnest($4::integer[], $5::text[], $6::text[], $7::bigint[], \
                 $8::text[], $9::text[]) \
                 AS r (line, kind, paid_on, amount_cents, description, reference) \
         ), new AS ( \
             INSERT INTO entry (tenant_id, case_id, id, import_batch_id, source_line) \
             SELECT $1, $2, uuidv7(), $3, line FROM row \
             RETURNING id, source_line \
         ) \
         INSERT INTO entry_version \
             (tenant_id, entry_id, version, kind, paid_on, amount_cents, description, reference) \
         SELECT $1, new.id, 1, row.kind, row.paid_on::date, row.amount_cents, row.description, \
             row.reference \
         FROM new JOIN row ON row.line = new.source_line",
    )
    .bind(tenant.0)
    .bind(case.uuid())
    .bind(batch.id.0)
    .bind(lines)
    .bind(kinds)
    .bind(days)
    .bind(cents)
    .bind(descriptions)
    .bind(references)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Stored::Yes(rows.len()))
}

/// A batch of a case with its entries as first recorded. `None` if the
/// case has no such batch, which includes one of another tenant.
pub async fn get(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
    id: BatchId,
) -> Result<Option<Batch>, sqlx::Error> {
    let mut tx = super::scoped(pool, tenant).await?;
    let found: Option<(String, Option<String>, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT source, file_name, file_sha256 FROM import_batch \
         WHERE tenant_id = $1 AND case_id = $2 AND id = $3",
    )
    .bind(tenant.0)
    .bind(case.uuid())
    .bind(id.0)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((source, file_name, file_sha256)) = found else {
        return Ok(None);
    };
    let source = match (source.as_str(), file_name, file_sha256) {
        ("paste", None, None) => Source::Paste,
        (code @ ("csv" | "ods"), Some(name), Some(hash)) => {
            let file = SourceFile {
                name: FileName::from_stored(name),
                sha256: hash
                    .try_into()
                    .map_err(|_| sqlx::Error::Decode("file hash of the wrong length".into()))?,
            };
            if code == "csv" {
                Source::Csv(file)
            } else {
                Source::Ods(file)
            }
        }
        _ => return Err(sqlx::Error::Decode("unknown import source".into())),
    };
    let rows: Vec<LineRow> = sqlx::query_as(
        "SELECT e.source_line, v.entry_id, v.version, v.kind, to_char(v.paid_on, 'YYYY-MM-DD'), \
             v.amount_cents, v.description, v.cancelled, v.reference \
         FROM entry e JOIN entry_version v \
             ON v.tenant_id = e.tenant_id AND v.entry_id = e.id AND v.version = 1 \
         WHERE e.tenant_id = $1 AND e.case_id = $2 AND e.import_batch_id = $3 \
         ORDER BY e.source_line",
    )
    .bind(tenant.0)
    .bind(case.uuid())
    .bind(id.0)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    let entries = rows
        .into_iter()
        .map(
            |(line, id, version, kind, paid_on, cents, description, cancelled, reference)| {
                let row: Row = (
                    id,
                    version,
                    kind,
                    paid_on,
                    cents,
                    description,
                    cancelled,
                    reference,
                );
                Ok(Imported {
                    line: usize::try_from(line)
                        .map_err(|_| sqlx::Error::Decode("negative source line".into()))?,
                    entry: decode(row)?.entry,
                })
            },
        )
        .collect::<Result<_, sqlx::Error>>()?;
    Ok(Some(Batch {
        id,
        source,
        entries,
    }))
}

/// source_line, then the columns of [`Row`].
type LineRow = (
    i32,
    Uuid,
    i32,
    String,
    String,
    i64,
    Option<String>,
    bool,
    Option<String>,
);

/// The latest batch of a case whose table had this content hash, if any.
pub async fn find_by_content(
    pool: &PgPool,
    tenant: TenantId,
    case: CaseId,
    content_sha256: &[u8; 32],
) -> Result<Option<BatchId>, sqlx::Error> {
    let mut tx = super::scoped(pool, tenant).await?;
    let id = sqlx::query_scalar(
        "SELECT id FROM import_batch \
         WHERE tenant_id = $1 AND case_id = $2 AND content_sha256 = $3 \
         ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .bind(tenant.0)
    .bind(case.uuid())
    .bind(&content_sha256[..])
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(id.map(BatchId))
}

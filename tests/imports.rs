//! Storage of import batches. Each test gets a fresh, migrated database
//! from the server at `DATABASE_URL`.

use jiff::civil::Date;
use sqlx::PgPool;
use steuerwork::domain::case::CaseLabel;
use steuerwork::domain::entry::{Description, Entry, EntryKind, PaymentAmount};
use steuerwork::domain::money::Eur;
use steuerwork::domain::period::TaxYear;
use steuerwork::import::file::{FileName, SourceFile};
use steuerwork::persistence::cases::{self, CaseId};
use steuerwork::persistence::entries::{self, Created};
use steuerwork::persistence::imports::{self, BatchId, Imported, NewBatch, Source, Stored};
use steuerwork::persistence::{self, TenantId};

fn entry(kind: EntryKind, day: i8, cents: i64, description: &str) -> Entry {
    Entry {
        reference: None,
        kind,
        paid_on: Date::new(2026, 3, day).unwrap(),
        amount: PaymentAmount::new(Eur::from_cents(cents)).unwrap(),
        description: Some(Description::parse(description).unwrap()),
    }
}

fn rows() -> Vec<Imported> {
    vec![
        Imported {
            line: 2,
            entry: entry(EntryKind::Receipt, 2, 120_000, "Muster GmbH – Rechnung 7"),
        },
        Imported {
            line: 4,
            entry: entry(EntryKind::Expense, 5, 4_990, "Software"),
        },
    ]
}

const HASH: [u8; 32] = [7; 32];

fn mapping() -> Vec<(&'static str, String)> {
    vec![("delimiter", "tab".to_owned()), ("date", "1".to_owned())]
}

fn batch<'a>(id: BatchId, mapping: &'a [(&'static str, String)]) -> NewBatch<'a> {
    NewBatch {
        id,
        source: Source::Paste,
        content_sha256: HASH,
        mapping,
    }
}

async fn new_case(pool: &PgPool, tenant: TenantId) -> CaseId {
    let label = CaseLabel::parse("Beispiel 2026").unwrap();
    cases::create(pool, tenant, &label, TaxYear::new(2026).unwrap())
        .await
        .unwrap()
}

#[sqlx::test]
async fn a_batch_stores_its_entries_with_their_lines(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = imports::new_id(&pool).await.unwrap();
    let mapping = mapping();

    let stored = imports::store(&pool, tenant, case, &batch(id, &mapping), |current| {
        assert!(current.is_empty());
        Some(rows())
    })
    .await
    .unwrap();
    assert_eq!(stored, Stored::Yes(2));

    let list = entries::list(&pool, tenant, case).await.unwrap();
    let listed: Vec<_> = list.iter().map(|current| &current.version.entry).collect();
    assert_eq!(listed, [&rows()[0].entry, &rows()[1].entry]);
    assert!(list.iter().all(|current| current.version.number == 1));

    let got = imports::get(&pool, tenant, case, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.id, id);
    assert_eq!(got.source, Source::Paste);
    assert_eq!(got.entries, rows());

    let recorded: (String, String) =
        sqlx::query_as("SELECT source, mapping::text FROM import_batch WHERE id = $1::text::uuid")
            .bind(id.to_string())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        recorded,
        (
            "paste".to_owned(),
            r#"{"date": "1", "delimiter": "tab"}"#.to_owned()
        )
    );
    assert_eq!(
        imports::find_by_content(&pool, tenant, case, &HASH)
            .await
            .unwrap(),
        Some(id)
    );
    assert_eq!(
        imports::find_by_content(&pool, tenant, case, &[8; 32])
            .await
            .unwrap(),
        None
    );
}

#[sqlx::test]
async fn a_file_batch_keeps_the_name_and_hash_of_its_file(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = imports::new_id(&pool).await.unwrap();
    let mapping = mapping();
    let file = SourceFile::new(FileName::clean("Umsätze März.csv"), b"Datum;Betrag\n");
    let batch = NewBatch {
        source: Source::Csv(file.clone()),
        ..batch(id, &mapping)
    };
    let stored = imports::store(&pool, tenant, case, &batch, |_| Some(rows())).await;
    assert_eq!(stored.unwrap(), Stored::Yes(2));

    let got = imports::get(&pool, tenant, case, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.source, Source::Csv(file));
    assert_eq!(got.entries, rows());
    let source: String = sqlx::query_scalar("SELECT source FROM import_batch")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(source, "csv");
}

#[sqlx::test]
async fn an_ods_batch_is_read_back_as_one(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = imports::new_id(&pool).await.unwrap();
    let mapping = mapping();
    let file = SourceFile::new(FileName::clean("Kasse 2026.ods"), b"PK\x03\x04");
    let batch = NewBatch {
        source: Source::Ods(file.clone()),
        ..batch(id, &mapping)
    };
    let stored = imports::store(&pool, tenant, case, &batch, |_| Some(rows())).await;
    assert_eq!(stored.unwrap(), Stored::Yes(2));
    let got = imports::get(&pool, tenant, case, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.source, Source::Ods(file));
}

#[sqlx::test]
async fn the_database_refuses_file_data_that_does_not_fit_the_source(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let insert = |source: &'static str, name: Option<&'static str>, hash: Option<Vec<u8>>| {
        sqlx::query(
            "INSERT INTO import_batch \
                 (tenant_id, case_id, id, source, content_sha256, mapping, file_name, file_sha256) \
             SELECT tenant_id, id, uuidv7(), $2, $3, '{}', $4, $5 \
             FROM tax_case WHERE id = $1::text::uuid",
        )
        .bind(case.to_string())
        .bind(source)
        .bind(&HASH[..])
        .bind(name)
        .bind(hash)
        .execute(&pool)
    };
    assert!(insert("csv", None, None).await.is_err());
    assert!(insert("csv", Some("a.csv"), None).await.is_err());
    assert!(
        insert("csv", Some("a.csv"), Some(vec![1; 31]))
            .await
            .is_err()
    );
    assert!(
        insert("csv", Some("a\nb.csv"), Some(vec![1; 32]))
            .await
            .is_err()
    );
    assert!(insert("csv", Some(""), Some(vec![1; 32])).await.is_err());
    assert!(
        insert("paste", Some("a.csv"), Some(vec![1; 32]))
            .await
            .is_err()
    );
    assert!(insert("ods", None, None).await.is_err());
    assert!(
        insert("xlsx", Some("a.xlsx"), Some(vec![1; 32]))
            .await
            .is_err()
    );
    assert!(
        insert("csv", Some("a.csv"), Some(vec![1; 32]))
            .await
            .is_ok()
    );
    assert!(
        insert("ods", Some("a.ods"), Some(vec![1; 32]))
            .await
            .is_ok()
    );
    assert!(insert("paste", None, None).await.is_ok());
}

#[sqlx::test]
async fn the_same_batch_sent_twice_is_stored_once(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = imports::new_id(&pool).await.unwrap();
    let mapping = mapping();
    let first = imports::store(&pool, tenant, case, &batch(id, &mapping), |_| Some(rows())).await;
    assert_eq!(first.unwrap(), Stored::Yes(2));

    let again = imports::store(&pool, tenant, case, &batch(id, &mapping), |_| {
        panic!("rows are not chosen for a batch that is stored already")
    })
    .await;
    assert_eq!(again.unwrap(), Stored::AlreadyStored);
    assert_eq!(entries::list(&pool, tenant, case).await.unwrap().len(), 2);
}

#[sqlx::test]
async fn the_rows_are_chosen_against_the_entries_stored_at_commit(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let manual = entries::new_id(&pool).await.unwrap();
    let stored = entry(EntryKind::Expense, 5, 4_990, "Software");
    let created = entries::create(&pool, tenant, case, manual, &stored).await;
    assert_eq!(created.unwrap(), Created::Yes);

    let id = imports::new_id(&pool).await.unwrap();
    let mapping = mapping();
    let refused = imports::store(&pool, tenant, case, &batch(id, &mapping), |current| {
        assert_eq!(current.len(), 1);
        assert_eq!(current[0].id, manual);
        None
    })
    .await;
    assert_eq!(refused.unwrap(), Stored::Changed);
    let empty = imports::store(&pool, tenant, case, &batch(id, &mapping), |_| {
        Some(Vec::new())
    })
    .await;
    assert_eq!(empty.unwrap(), Stored::Changed);

    assert_eq!(imports::get(&pool, tenant, case, id).await.unwrap(), None);
    assert_eq!(entries::list(&pool, tenant, case).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn a_batch_id_of_another_case_is_refused(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let other = new_case(&pool, tenant).await;
    let id = imports::new_id(&pool).await.unwrap();
    let mapping = mapping();
    let first = imports::store(&pool, tenant, case, &batch(id, &mapping), |_| Some(rows())).await;
    assert_eq!(first.unwrap(), Stored::Yes(2));

    let reused = imports::store(&pool, tenant, other, &batch(id, &mapping), |_| Some(rows())).await;
    assert_eq!(reused.unwrap(), Stored::OtherCase);
    assert_eq!(imports::get(&pool, tenant, other, id).await.unwrap(), None);
    assert!(
        entries::list(&pool, tenant, other)
            .await
            .unwrap()
            .is_empty()
    );
}

#[sqlx::test]
async fn batches_never_cross_tenants(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = imports::new_id(&pool).await.unwrap();
    let mapping = mapping();
    let stored = imports::store(&pool, tenant, case, &batch(id, &mapping), |_| Some(rows())).await;
    assert_eq!(stored.unwrap(), Stored::Yes(2));

    let stranger = persistence::create_tenant(&pool, "Andere").await.unwrap();
    assert_eq!(imports::get(&pool, stranger, case, id).await.unwrap(), None);
    assert_eq!(
        imports::find_by_content(&pool, stranger, case, &HASH)
            .await
            .unwrap(),
        None
    );
    // The stranger's case can't be locked, because it is not theirs.
    let foreign = imports::store(
        &pool,
        stranger,
        case,
        &batch(id, &mapping),
        |_| Some(rows()),
    )
    .await;
    assert!(foreign.is_err());
}

#[sqlx::test]
async fn a_failing_row_stores_nothing_of_the_batch(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = imports::new_id(&pool).await.unwrap();
    let mapping = mapping();
    // Two rows on the same source line break the one-entry-per-line rule.
    let mut twice = rows();
    twice[1].line = twice[0].line;
    let failed = imports::store(&pool, tenant, case, &batch(id, &mapping), |_| Some(twice)).await;
    assert!(failed.is_err());
    assert_eq!(imports::get(&pool, tenant, case, id).await.unwrap(), None);
    assert!(entries::list(&pool, tenant, case).await.unwrap().is_empty());
}

#[sqlx::test]
async fn batches_cannot_be_changed_or_deleted(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = imports::new_id(&pool).await.unwrap();
    let mapping = mapping();
    let stored = imports::store(&pool, tenant, case, &batch(id, &mapping), |_| Some(rows())).await;
    assert_eq!(stored.unwrap(), Stored::Yes(2));

    let update = sqlx::query("UPDATE import_batch SET source = 'paste'")
        .execute(&pool)
        .await;
    assert!(update.is_err());
    let delete = sqlx::query("DELETE FROM import_batch").execute(&pool).await;
    assert!(delete.is_err());
}

#[sqlx::test]
async fn an_entry_cannot_point_at_a_batch_of_another_case(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let other = new_case(&pool, tenant).await;
    let id = imports::new_id(&pool).await.unwrap();
    let mapping = mapping();
    let stored = imports::store(&pool, tenant, case, &batch(id, &mapping), |_| Some(rows())).await;
    assert_eq!(stored.unwrap(), Stored::Yes(2));

    let moved = sqlx::query(
        "INSERT INTO entry (tenant_id, case_id, id, import_batch_id, source_line) \
         SELECT tenant_id, $1::text::uuid, uuidv7(), id, 9 FROM import_batch",
    )
    .bind(other.to_string())
    .execute(&pool)
    .await;
    assert!(moved.is_err());
    let half = sqlx::query(
        "INSERT INTO entry (tenant_id, case_id, id, import_batch_id) \
         SELECT tenant_id, case_id, uuidv7(), id FROM import_batch",
    )
    .execute(&pool)
    .await;
    assert!(half.is_err());
}

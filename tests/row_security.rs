//! Row-level security, tested with the application's own checks bypassed:
//! plain SQL without any tenant condition, run the way tenant queries run
//! (as `steuerwork_app`, with `app.tenant_id` set). One missing check in
//! the code must not be enough to reach another tenant.

use sqlx::{AssertSqlSafe, PgPool, Postgres, Transaction};
use steuerwork::domain::case::CaseLabel;
use steuerwork::domain::period::TaxYear;
use steuerwork::persistence::{self, TenantId, cases};

/// A transaction like the application's tenant queries; `None` sets no
/// tenant at all.
async fn as_app(pool: &PgPool, tenant: Option<TenantId>) -> Transaction<'static, Postgres> {
    let mut tx = pool.begin().await.unwrap();
    sqlx::query("SELECT set_config('role', 'steuerwork_app', true)")
        .execute(&mut *tx)
        .await
        .unwrap();
    if let Some(tenant) = tenant {
        sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
            .bind(tenant.to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
    }
    tx
}

async fn count(tx: &mut Transaction<'static, Postgres>, table: &str) -> i64 {
    // `table` comes from the fixed lists in this file.
    sqlx::query_scalar(AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(&mut **tx)
        .await
        .unwrap()
}

async fn two_tenants(pool: &PgPool) -> (TenantId, TenantId) {
    let home = persistence::single_tenant(pool).await.unwrap();
    let practice = persistence::create_tenant(pool, "Praxis").await.unwrap();
    for (tenant, label) in [
        (home, "Haushalt"),
        (practice, "Praxis"),
        (practice, "Praxis 2"),
    ] {
        cases::create(
            pool,
            tenant,
            &CaseLabel::parse(label).unwrap(),
            TaxYear::new(2026).unwrap(),
        )
        .await
        .unwrap();
    }
    (home, practice)
}

#[sqlx::test]
async fn a_query_without_tenant_condition_sees_only_its_tenant(pool: PgPool) {
    let (home, practice) = two_tenants(&pool).await;
    let mut tx = as_app(&pool, Some(home)).await;
    assert_eq!(count(&mut tx, "tax_case").await, 1);
    let labels: Vec<String> = sqlx::query_scalar("SELECT label FROM tax_case")
        .fetch_all(&mut *tx)
        .await
        .unwrap();
    assert_eq!(labels, ["Haushalt"]);
    tx.rollback().await.unwrap();

    let mut tx = as_app(&pool, Some(practice)).await;
    assert_eq!(count(&mut tx, "tax_case").await, 2);
    tx.rollback().await.unwrap();

    // Without a tenant nothing is visible at all.
    let mut tx = as_app(&pool, None).await;
    for table in [
        "tax_case",
        "eligibility_answer",
        "entry",
        "entry_version",
        "import_batch",
    ] {
        assert_eq!(count(&mut tx, table).await, 0, "{table}");
    }
}

#[sqlx::test]
async fn rows_of_another_tenant_can_be_neither_written_nor_changed(pool: PgPool) {
    let (home, practice) = two_tenants(&pool).await;
    let mut tx = as_app(&pool, Some(home)).await;
    let insert =
        sqlx::query("INSERT INTO tax_case (tenant_id, label, tax_year) VALUES ($1, 'Fremd', 2026)")
            .bind(uuid(practice))
            .execute(&mut *tx)
            .await;
    let err = insert.unwrap_err().to_string();
    assert!(err.contains("row-level security"), "{err}");
    tx.rollback().await.unwrap();

    let mut tx = as_app(&pool, Some(home)).await;
    let changed = sqlx::query("UPDATE tax_case SET label = 'Geändert'")
        .execute(&mut *tx)
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(changed, 1, "only the own case");
    // Nothing may be deleted, own rows neither.
    let delete = sqlx::query("DELETE FROM tax_case").execute(&mut *tx).await;
    assert!(
        delete
            .unwrap_err()
            .to_string()
            .contains("permission denied")
    );
    tx.rollback().await.unwrap();

    let practice_labels: Vec<String> =
        sqlx::query_scalar("SELECT label FROM tax_case WHERE tenant_id = $1 ORDER BY label")
            .bind(uuid(practice))
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(practice_labels, ["Praxis", "Praxis 2"]);
}

#[sqlx::test]
async fn the_app_role_reaches_no_account_data_and_bypasses_nothing(pool: PgPool) {
    let (super_user, bypass, owns): (bool, bool, i64) = sqlx::query_as(
        "SELECT r.rolsuper, r.rolbypassrls, \
             (SELECT count(*) FROM pg_tables WHERE tableowner = r.rolname) \
         FROM pg_roles r WHERE r.rolname = 'steuerwork_app'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(!super_user && !bypass);
    assert_eq!(owns, 0);
    let mut tx = as_app(&pool, None).await;
    for table in ["account", "identity", "session", "membership", "tenant"] {
        let read = sqlx::query(AssertSqlSafe(format!("SELECT 1 FROM {table}")))
            .execute(&mut *tx)
            .await;
        assert!(
            read.unwrap_err().to_string().contains("permission denied"),
            "{table}"
        );
        tx.rollback().await.unwrap();
        tx = as_app(&pool, None).await;
    }
}

/// A new tenant-owned table must get row-level security and its policy in
/// the same migration. Account tables carry a tenant too, but belong to
/// the sign-in, which the application role never touches.
#[sqlx::test]
async fn every_tenant_owned_table_has_row_security(pool: PgPool) {
    let unprotected: Vec<String> = sqlx::query_scalar(
        "SELECT c.relname::text FROM pg_class c \
         JOIN pg_attribute a ON a.attrelid = c.oid AND a.attname = 'tenant_id' AND NOT a.attisdropped \
         WHERE c.relkind = 'r' AND c.relnamespace = 'public'::regnamespace \
             AND c.relname NOT IN ('membership', 'session') \
             AND (NOT c.relrowsecurity \
                  OR NOT EXISTS (SELECT 1 FROM pg_policy p WHERE p.polrelid = c.oid)) \
         ORDER BY 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(unprotected, Vec::<String>::new());
}

fn uuid(tenant: TenantId) -> uuid::Uuid {
    uuid::Uuid::parse_str(&tenant.to_string()).unwrap()
}

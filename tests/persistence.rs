//! Storage in PostgreSQL. Each test gets a fresh, migrated database from
//! the server at `DATABASE_URL` (see CONTRIBUTING.md).

use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use steuerwork::domain::case::CaseLabel;
use steuerwork::domain::period::TaxYear;
use steuerwork::persistence::{self, SingleTenantError, cases};

fn label(text: &str) -> CaseLabel {
    CaseLabel::parse(text).unwrap()
}

fn year(year: i32) -> TaxYear {
    TaxYear::new(year).unwrap()
}

#[sqlx::test]
async fn first_migration_creates_one_tenant(pool: PgPool) {
    assert!(persistence::single_tenant(&pool).await.is_ok());
}

#[sqlx::test]
async fn migrating_again_changes_nothing(pool: PgPool) {
    persistence::migrate(&pool).await.unwrap();
    assert!(persistence::single_tenant(&pool).await.is_ok());
}

#[sqlx::test]
async fn single_tenant_mode_refuses_a_second_tenant(pool: PgPool) {
    persistence::create_tenant(&pool, "Zweiter Haushalt")
        .await
        .unwrap();
    assert!(matches!(
        persistence::single_tenant(&pool).await,
        Err(SingleTenantError::NotSingle(2))
    ));
}

#[sqlx::test]
async fn a_new_tenant_has_no_cases(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    assert_eq!(cases::list(&pool, tenant).await.unwrap(), []);
}

#[sqlx::test]
async fn cases_are_listed_oldest_first(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let first = cases::create(&pool, tenant, &label("Erster Fall"), year(2026))
        .await
        .unwrap();
    let second = cases::create(&pool, tenant, &label("Zweiter Fall"), year(2026))
        .await
        .unwrap();
    assert_ne!(first, second);

    let listed = cases::list(&pool, tenant).await.unwrap();
    let ids: Vec<_> = listed.iter().map(|case| case.id).collect();
    assert_eq!(ids, [first, second]);
    assert_eq!(listed[0].label.as_str(), "Erster Fall");
    assert_eq!(listed[1].label.as_str(), "Zweiter Fall");
}

#[sqlx::test]
async fn a_case_survives_a_restart(pool_options: PgPoolOptions, connect: PgConnectOptions) {
    let pool = pool_options
        .clone()
        .connect_with(connect.clone())
        .await
        .unwrap();
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let id = cases::create(&pool, tenant, &label("Beispiel 2026"), year(2026))
        .await
        .unwrap();
    pool.close().await;

    let pool = pool_options.connect_with(connect).await.unwrap();
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let listed = cases::list(&pool, tenant).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, id);
    assert_eq!(listed[0].label.as_str(), "Beispiel 2026");
    assert_eq!(listed[0].tax_year, Some(year(2026)));
}

#[sqlx::test]
async fn tenants_see_only_their_own_cases(pool: PgPool) {
    let own = persistence::single_tenant(&pool).await.unwrap();
    let other = persistence::create_tenant(&pool, "Anderer Haushalt")
        .await
        .unwrap();
    cases::create(&pool, own, &label("Eigener Fall"), year(2026))
        .await
        .unwrap();

    assert_eq!(cases::list(&pool, other).await.unwrap(), []);
    assert_eq!(cases::list(&pool, own).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn the_database_refuses_invalid_labels(pool: PgPool) {
    for bad in ["", " padded ", &"x".repeat(CaseLabel::MAX_CHARS + 1)] {
        let result =
            sqlx::query("INSERT INTO tax_case (tenant_id, label) SELECT id, $1 FROM tenant")
                .bind(bad)
                .execute(&pool)
                .await;
        assert!(result.is_err(), "accepted label {bad:?}");
    }
}

#[sqlx::test]
async fn the_database_refuses_invalid_years(pool: PgPool) {
    for bad in [0_i16, 999, 10_000, -2026] {
        let result = sqlx::query(
            "INSERT INTO tax_case (tenant_id, label, tax_year) SELECT id, 'Fall', $1 FROM tenant",
        )
        .bind(bad)
        .execute(&pool)
        .await;
        assert!(result.is_err(), "accepted year {bad}");
    }
}

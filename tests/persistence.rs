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

/// Marks `pool`'s database as migrated by a newer SteuerWork, with a
/// schema version this binary doesn't have.
async fn migrate_as_newer_version(pool: &PgPool) -> i64 {
    let newer = persistence::known_schema() + 1;
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) \
         VALUES ($1, 'from a newer version', true, '\\x00', 0)",
    )
    .bind(newer)
    .execute(pool)
    .await
    .unwrap();
    newer
}

#[sqlx::test]
async fn every_applied_schema_is_known_after_migrating(pool: PgPool) {
    assert_eq!(persistence::unknown_schema(&pool).await.unwrap(), None);
    assert!(persistence::known_schema() >= 12);
}

#[sqlx::test(migrations = false)]
async fn a_database_never_migrated_has_no_unknown_schema(pool: PgPool) {
    assert_eq!(persistence::unknown_schema(&pool).await.unwrap(), None);
}

#[sqlx::test]
async fn a_schema_from_a_newer_version_is_refused(pool: PgPool) {
    let newer = migrate_as_newer_version(&pool).await;
    assert_eq!(
        persistence::unknown_schema(&pool).await.unwrap(),
        Some(newer)
    );
    assert!(matches!(
        persistence::migrate(&pool).await,
        Err(sqlx::migrate::MigrateError::VersionMissing(version)) if version == newer
    ));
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

#[sqlx::test]
async fn answers_are_stored_per_case(pool: PgPool) {
    use steuerwork::domain::eligibility::Question;
    use steuerwork::domain::fact::Fact;
    use steuerwork::persistence::eligibility::{self, Answer, Saved};

    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let first = cases::create(&pool, tenant, &label("Erster Fall"), year(2026))
        .await
        .unwrap();
    let second = cases::create(&pool, tenant, &label("Zweiter Fall"), year(2026))
        .await
        .unwrap();
    let question = Question::Loans;

    let saved = eligibility::save(&pool, tenant, first, question, Fact::Missing, Answer::No).await;
    assert_eq!(saved.unwrap(), Saved::Yes);
    let answers = eligibility::answers(&pool, tenant, first).await.unwrap();
    assert_eq!(answers.get(question), Fact::Known(false));
    assert_eq!(answers.get(Question::MixedUse), Fact::Missing);
    let other = eligibility::answers(&pool, tenant, second).await.unwrap();
    assert_eq!(other.get(question), Fact::Missing);

    // A change based on an outdated answer is refused, one based on the
    // stored answer goes through.
    let stale = eligibility::save(&pool, tenant, first, question, Fact::Missing, Answer::Yes).await;
    assert_eq!(stale.unwrap(), Saved::Conflict);
    let stale = eligibility::save(
        &pool,
        tenant,
        first,
        question,
        Fact::Known(true),
        Answer::Unknown,
    )
    .await;
    assert_eq!(stale.unwrap(), Saved::Conflict);
    let current = eligibility::save(
        &pool,
        tenant,
        first,
        question,
        Fact::Known(false),
        Answer::Unknown,
    )
    .await;
    assert_eq!(current.unwrap(), Saved::Yes);
    let answers = eligibility::answers(&pool, tenant, first).await.unwrap();
    assert_eq!(answers.get(question), Fact::Unknown);
}

#[sqlx::test]
async fn answers_never_cross_tenants(pool: PgPool) {
    use steuerwork::domain::eligibility::Question;
    use steuerwork::domain::fact::Fact;
    use steuerwork::persistence::eligibility::{self, Answer};

    let own = persistence::single_tenant(&pool).await.unwrap();
    let other = persistence::create_tenant(&pool, "Anderer Haushalt")
        .await
        .unwrap();
    let case = cases::create(&pool, own, &label("Eigener Fall"), year(2026))
        .await
        .unwrap();
    eligibility::save(&pool, own, case, Question::Loans, Fact::Missing, Answer::No)
        .await
        .unwrap();

    // The other tenant neither sees the answers nor can add to the case.
    let seen = eligibility::answers(&pool, other, case).await.unwrap();
    assert_eq!(seen.get(Question::Loans), Fact::Missing);
    let written = eligibility::save(
        &pool,
        other,
        case,
        Question::MixedUse,
        Fact::Missing,
        Answer::No,
    )
    .await;
    assert!(written.is_err());
    assert_eq!(cases::get(&pool, other, case).await.unwrap(), None);
}

#[sqlx::test]
async fn the_database_refuses_invalid_answers(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    cases::create(&pool, tenant, &label("Fall"), year(2026))
        .await
        .unwrap();
    let id: uuid::Uuid = sqlx::query_scalar("SELECT id FROM tax_case")
        .fetch_one(&pool)
        .await
        .unwrap();
    for (question, answer) in [
        ("loans", "maybe"),
        ("loans", ""),
        ("Loans", "yes"),
        ("", "yes"),
    ] {
        let result = sqlx::query(
            "INSERT INTO eligibility_answer (tenant_id, case_id, question, answer) \
             SELECT id, $1, $2, $3 FROM tenant",
        )
        .bind(id)
        .bind(question)
        .bind(answer)
        .execute(&pool)
        .await;
        assert!(result.is_err(), "accepted {question:?} = {answer:?}");
    }
}

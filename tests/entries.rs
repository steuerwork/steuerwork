//! Storage of receipts and expenses with their versions. Each test gets a
//! fresh, migrated database from the server at `DATABASE_URL`.

use jiff::civil::Date;
use sqlx::PgPool;
use steuerwork::domain::case::CaseLabel;
use steuerwork::domain::entry::{Description, Entry, EntryKind, PaymentAmount, Reference, Totals};
use steuerwork::domain::money::Eur;
use steuerwork::domain::period::TaxYear;
use steuerwork::persistence::cases::{self, CaseId};
use steuerwork::persistence::entries::{self, Change, Created, Current, Saved, TableSaved};
use steuerwork::persistence::{self, TenantId};

fn entry(kind: EntryKind, paid_on: Date, cents: i64, description: &str) -> Entry {
    Entry {
        reference: None,
        kind,
        paid_on,
        amount: PaymentAmount::new(Eur::from_cents(cents)).unwrap(),
        description: Some(Description::parse(description).unwrap()),
    }
}

fn receipt() -> Entry {
    entry(
        EntryKind::Receipt,
        Date::constant(2026, 3, 15),
        3_000_000,
        "Honorar Projekt A",
    )
}

fn expense() -> Entry {
    entry(
        EntryKind::Expense,
        Date::constant(2026, 2, 1),
        600_000,
        "Software-Abonnement",
    )
}

async fn new_case(pool: &PgPool, tenant: TenantId) -> CaseId {
    let label = CaseLabel::parse("Beispiel 2026").unwrap();
    cases::create(pool, tenant, &label, TaxYear::new(2026).unwrap())
        .await
        .unwrap()
}

fn counted(list: &[Current]) -> Totals {
    Totals::of(
        list.iter()
            .filter(|current| !current.version.cancelled)
            .map(|current| &current.version.entry),
    )
    .unwrap()
}

#[sqlx::test]
async fn two_entries_are_listed_by_payment_date(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let first = entries::new_id(&pool).await.unwrap();
    let second = entries::new_id(&pool).await.unwrap();
    assert_ne!(first, second);

    let created = entries::create(&pool, tenant, case, first, &receipt()).await;
    assert_eq!(created.unwrap(), Created::Yes);
    let created = entries::create(&pool, tenant, case, second, &expense()).await;
    assert_eq!(created.unwrap(), Created::Yes);

    let list = entries::list(&pool, tenant, case).await.unwrap();
    let ids: Vec<_> = list.iter().map(|current| current.id).collect();
    assert_eq!(ids, [second, first]);
    assert_eq!(list[0].version.entry, expense());
    assert_eq!(list[0].version.number, 1);
    assert!(!list[0].version.cancelled);
    assert_eq!(list[1].version.entry, receipt());
    assert_eq!(
        counted(&list),
        Totals {
            receipts: Eur::from_cents(3_000_000),
            expenses: Eur::from_cents(600_000),
        }
    );
}

#[sqlx::test]
async fn the_same_form_sent_twice_stores_one_entry(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = entries::new_id(&pool).await.unwrap();

    let first = entries::create(&pool, tenant, case, id, &receipt()).await;
    let again = entries::create(&pool, tenant, case, id, &receipt()).await;
    assert_eq!(first.unwrap(), Created::Yes);
    assert_eq!(again.unwrap(), Created::AlreadyExists);

    let list = entries::list(&pool, tenant, case).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(counted(&list).receipts, Eur::from_cents(3_000_000));
}

#[sqlx::test]
async fn a_correction_replaces_the_counted_values_and_keeps_the_old(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = entries::new_id(&pool).await.unwrap();
    entries::create(&pool, tenant, case, id, &receipt())
        .await
        .unwrap();

    let corrected = entry(
        EntryKind::Receipt,
        Date::constant(2026, 3, 16),
        2_900_000,
        "Honorar Projekt A, Teilbetrag",
    );
    let saved = entries::correct(&pool, tenant, case, id, 1, &corrected).await;
    assert_eq!(saved.unwrap(), Saved::Yes);

    // Counted once, with the corrected amount.
    let list = entries::list(&pool, tenant, case).await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].version.number, 2);
    assert_eq!(list[0].version.entry, corrected);
    assert_eq!(counted(&list).receipts, Eur::from_cents(2_900_000));

    let history = entries::history(&pool, tenant, case, id)
        .await
        .unwrap()
        .unwrap();
    let numbers: Vec<_> = history.iter().map(|version| version.number).collect();
    assert_eq!(numbers, [1, 2]);
    assert_eq!(history[0].entry, receipt());
    assert_eq!(history[1].entry, corrected);

    // All entries of the case at once give the same versions, each with
    // the time it was stored, in order.
    let histories = entries::histories(&pool, tenant, case).await.unwrap();
    assert_eq!(histories.len(), 1);
    assert_eq!(histories[0].id, id);
    let versions: Vec<_> = histories[0]
        .versions
        .iter()
        .map(|recorded| recorded.version.clone())
        .collect();
    assert_eq!(versions, history);
    assert!(histories[0].versions[0].recorded_at <= histories[0].versions[1].recorded_at);
    assert_eq!(histories[0].current().as_ref(), list.first());
}

#[sqlx::test]
async fn a_change_based_on_an_old_version_is_refused(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = entries::new_id(&pool).await.unwrap();
    entries::create(&pool, tenant, case, id, &receipt())
        .await
        .unwrap();
    let first_tab = entry(
        EntryKind::Receipt,
        Date::constant(2026, 3, 15),
        100,
        "Tab 1",
    );
    let second_tab = entry(
        EntryKind::Receipt,
        Date::constant(2026, 3, 15),
        200,
        "Tab 2",
    );

    let saved = entries::correct(&pool, tenant, case, id, 1, &first_tab).await;
    assert_eq!(saved.unwrap(), Saved::Yes);
    let stale = entries::correct(&pool, tenant, case, id, 1, &second_tab).await;
    assert_eq!(stale.unwrap(), Saved::Conflict);
    let stale = entries::cancel(&pool, tenant, case, id, 1, &receipt()).await;
    assert_eq!(stale.unwrap(), Saved::Conflict);
    let ahead = entries::correct(&pool, tenant, case, id, 3, &second_tab).await;
    assert_eq!(ahead.unwrap(), Saved::Conflict);

    let list = entries::list(&pool, tenant, case).await.unwrap();
    assert_eq!(list[0].version.entry, first_tab);
}

#[sqlx::test]
async fn a_cancelled_entry_stays_listed_but_stops_counting(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let kept = entries::new_id(&pool).await.unwrap();
    let cancelled = entries::new_id(&pool).await.unwrap();
    entries::create(&pool, tenant, case, kept, &expense())
        .await
        .unwrap();
    entries::create(&pool, tenant, case, cancelled, &receipt())
        .await
        .unwrap();

    let saved = entries::cancel(&pool, tenant, case, cancelled, 1, &receipt()).await;
    assert_eq!(saved.unwrap(), Saved::Yes);

    let list = entries::list(&pool, tenant, case).await.unwrap();
    assert_eq!(list.len(), 2);
    let entry = list.iter().find(|current| current.id == cancelled).unwrap();
    assert!(entry.version.cancelled);
    assert_eq!(entry.version.number, 2);
    assert_eq!(entry.version.entry, receipt());
    assert_eq!(
        counted(&list),
        Totals {
            receipts: Eur::ZERO,
            expenses: Eur::from_cents(600_000),
        }
    );
}

#[sqlx::test]
async fn entries_belong_to_their_case(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let other_case = new_case(&pool, tenant).await;
    let id = entries::new_id(&pool).await.unwrap();
    entries::create(&pool, tenant, case, id, &receipt())
        .await
        .unwrap();

    assert_eq!(entries::list(&pool, tenant, other_case).await.unwrap(), []);
    let histories = entries::histories(&pool, tenant, other_case).await;
    assert_eq!(histories.unwrap(), []);
    let history = entries::history(&pool, tenant, other_case, id).await;
    assert_eq!(history.unwrap(), None);
    let saved = entries::correct(&pool, tenant, other_case, id, 1, &expense()).await;
    assert_eq!(saved.unwrap(), Saved::Conflict);
    // Reusing the id for the other case doesn't move or copy the entry.
    let created = entries::create(&pool, tenant, other_case, id, &expense()).await;
    assert_eq!(created.unwrap(), Created::AlreadyExists);
    assert_eq!(entries::list(&pool, tenant, other_case).await.unwrap(), []);
}

#[sqlx::test]
async fn entries_never_cross_tenants(pool: PgPool) {
    let own = persistence::single_tenant(&pool).await.unwrap();
    let other = persistence::create_tenant(&pool, "Anderer Haushalt")
        .await
        .unwrap();
    let case = new_case(&pool, own).await;
    let id = entries::new_id(&pool).await.unwrap();
    entries::create(&pool, own, case, id, &receipt())
        .await
        .unwrap();

    assert_eq!(entries::list(&pool, other, case).await.unwrap(), []);
    assert_eq!(entries::histories(&pool, other, case).await.unwrap(), []);
    assert_eq!(
        entries::history(&pool, other, case, id).await.unwrap(),
        None
    );
    let saved = entries::correct(&pool, other, case, id, 1, &expense()).await;
    assert_eq!(saved.unwrap(), Saved::Conflict);
    let saved = entries::cancel(&pool, other, case, id, 1, &receipt()).await;
    assert_eq!(saved.unwrap(), Saved::Conflict);
    // The other tenant cannot add entries to the case either.
    let fresh = entries::new_id(&pool).await.unwrap();
    assert!(
        entries::create(&pool, other, case, fresh, &expense())
            .await
            .is_err()
    );
    assert_eq!(
        entries::history(&pool, own, case, id)
            .await
            .unwrap()
            .unwrap()
            .len(),
        1
    );
}

#[sqlx::test]
async fn versions_cannot_be_changed_or_deleted(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = entries::new_id(&pool).await.unwrap();
    entries::create(&pool, tenant, case, id, &receipt())
        .await
        .unwrap();

    for statement in [
        "UPDATE entry_version SET amount_cents = 1",
        "UPDATE entry_version SET cancelled = true",
        "DELETE FROM entry_version",
    ] {
        let result = sqlx::query(statement).execute(&pool).await;
        assert!(result.is_err(), "{statement}");
    }
    let history = entries::history(&pool, tenant, case, id).await.unwrap();
    assert_eq!(history.unwrap()[0].entry, receipt());
}

#[sqlx::test]
async fn stores_a_description_of_the_longest_allowed_length(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = entries::new_id(&pool).await.unwrap();
    let mut longest = receipt();
    longest.description = Some(Description::parse(&"ä".repeat(Description::MAX_CHARS)).unwrap());
    entries::create(&pool, tenant, case, id, &longest)
        .await
        .unwrap();
    let list = entries::list(&pool, tenant, case).await.unwrap();
    assert_eq!(list[0].version.entry, longest);
}

#[sqlx::test]
async fn the_database_refuses_invalid_versions(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = entries::new_id(&pool).await.unwrap();
    entries::create(&pool, tenant, case, id, &receipt())
        .await
        .unwrap();
    let too_long = "x".repeat(Description::MAX_CHARS + 1);
    // Distinct versions, so each row can fail only by its own fault. The
    // first row is valid and shows that the statement itself works.
    for (version, kind, cents, description) in [
        (2, "expense", 100_i64, "Gültig"),
        (0, "receipt", 100, "Null"),
        (3, "refund", 100, "Art"),
        (4, "receipt", 0, "Null Euro"),
        (5, "receipt", -100, "Negativ"),
        (6, "receipt", 100_000_000_000, "Zu groß"),
        (7, "receipt", 100, ""),
        (8, "receipt", 100, " Leerzeichen "),
        (9, "receipt", 100, too_long.as_str()),
    ] {
        let result = sqlx::query(
            "INSERT INTO entry_version \
                 (tenant_id, entry_id, version, kind, paid_on, amount_cents, description) \
             SELECT tenant_id, entry_id, $1, $2, paid_on, $3, $4 FROM entry_version",
        )
        .bind(version)
        .bind(kind)
        .bind(cents)
        .bind(description)
        .execute(&pool)
        .await;
        assert_eq!(
            result.is_ok(),
            version == 2,
            "{version} {kind} {cents} {description:?}"
        );
    }
}

#[sqlx::test]
async fn entries_of_a_table_are_stored_together_or_not_at_all(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let ids = entries::new_ids(&pool, 3).await.unwrap();
    assert_eq!(ids.len(), 3);
    assert!(ids[0] != ids[1] && ids[1] != ids[2]);
    let new = vec![(ids[0], receipt()), (ids[1], expense())];

    let stored = entries::save_table(&pool, tenant, case, &new, &[])
        .await
        .unwrap();
    assert_eq!(stored, TableSaved::Yes);
    let list = entries::list(&pool, tenant, case).await.unwrap();
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|current| current.version.number == 1));

    // The same table again stores nothing and says so.
    let again = entries::save_table(&pool, tenant, case, &new, &[])
        .await
        .unwrap();
    assert_eq!(again, TableSaved::Yes);

    // One row stored before, with other values: nothing of the table is
    // stored, not even the new row.
    let changed = vec![(ids[1], receipt()), (ids[2], expense())];
    let conflict = entries::save_table(&pool, tenant, case, &changed, &[])
        .await
        .unwrap();
    assert_eq!(conflict, TableSaved::Taken);
    assert_eq!(entries::list(&pool, tenant, case).await.unwrap().len(), 2);

    // An id twice in one table is refused as a whole.
    let fresh = entries::new_ids(&pool, 1).await.unwrap()[0];
    let twice = vec![(fresh, receipt()), (fresh, receipt())];
    let conflict = entries::save_table(&pool, tenant, case, &twice, &[])
        .await
        .unwrap();
    assert_eq!(conflict, TableSaved::Taken);
    assert_eq!(entries::list(&pool, tenant, case).await.unwrap().len(), 2);
}

#[sqlx::test]
async fn table_entries_never_land_in_another_case_or_tenant(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let other_case = new_case(&pool, tenant).await;
    let ids = entries::new_ids(&pool, 1).await.unwrap();
    let new = vec![(ids[0], receipt())];
    let stored = entries::save_table(&pool, tenant, case, &new, &[])
        .await
        .unwrap();
    assert_eq!(stored, TableSaved::Yes);
    let elsewhere = entries::save_table(&pool, tenant, other_case, &new, &[])
        .await
        .unwrap();
    assert_eq!(elsewhere, TableSaved::Taken);
    assert!(
        entries::list(&pool, tenant, other_case)
            .await
            .unwrap()
            .is_empty()
    );

    let other = persistence::create_tenant(&pool, "Andere").await.unwrap();
    let foreign_case = new_case(&pool, other).await;
    let fresh = entries::new_ids(&pool, 1).await.unwrap();
    let foreign = vec![(fresh[0], expense())];
    let stored = entries::save_table(&pool, other, foreign_case, &foreign, &[])
        .await
        .unwrap();
    assert_eq!(stored, TableSaved::Yes);
    assert_eq!(entries::list(&pool, tenant, case).await.unwrap().len(), 1);
}

#[sqlx::test]
async fn a_reference_is_kept_with_its_version(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = entries::new_id(&pool).await.unwrap();
    let with_reference = Entry {
        reference: Reference::parse_optional("RE-2026-014").unwrap(),
        ..receipt()
    };
    let created = entries::create(&pool, tenant, case, id, &with_reference).await;
    assert_eq!(created.unwrap(), Created::Yes);
    let without = Entry {
        reference: None,
        ..with_reference.clone()
    };
    let saved = entries::correct(&pool, tenant, case, id, 1, &without).await;
    assert_eq!(saved.unwrap(), Saved::Yes);

    let history = entries::history(&pool, tenant, case, id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(history[0].entry, with_reference);
    assert_eq!(history[1].entry.reference, None);

    let ids = entries::new_ids(&pool, 2).await.unwrap();
    let table = vec![(ids[0], with_reference.clone()), (ids[1], expense())];
    let stored = entries::save_table(&pool, tenant, case, &table, &[])
        .await
        .unwrap();
    assert_eq!(stored, TableSaved::Yes);
    let again = entries::save_table(&pool, tenant, case, &table, &[])
        .await
        .unwrap();
    assert_eq!(again, TableSaved::Yes);
    let list = entries::list(&pool, tenant, case).await.unwrap();
    assert_eq!(
        list.iter()
            .filter(|current| current.version.entry.reference.is_some())
            .count(),
        1
    );
}

#[sqlx::test]
async fn the_database_refuses_invalid_references(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let id = entries::new_id(&pool).await.unwrap();
    entries::create(&pool, tenant, case, id, &receipt())
        .await
        .unwrap();
    for reference in ["", " RE ", "RE\t1", &"x".repeat(51)] {
        let result = sqlx::query(
            "INSERT INTO entry_version \
                 (tenant_id, entry_id, version, kind, paid_on, amount_cents, description, reference) \
             SELECT tenant_id, entry_id, 2, kind, paid_on, amount_cents, description, $2 \
             FROM entry_version WHERE entry_id = $1::text::uuid",
        )
        .bind(id.to_string())
        .bind(reference)
        .execute(&pool)
        .await;
        assert!(result.is_err(), "{reference:?}");
    }
}

#[sqlx::test]
async fn a_reference_may_stand_in_for_the_description(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let ids = entries::new_ids(&pool, 1).await.unwrap();
    let by_document = Entry {
        reference: Reference::parse_optional("RE-2026-014").unwrap(),
        description: None,
        ..expense()
    };
    assert!(by_document.is_traceable());
    let table = vec![(ids[0], by_document.clone())];
    let stored = entries::save_table(&pool, tenant, case, &table, &[])
        .await
        .unwrap();
    assert_eq!(stored, TableSaved::Yes);
    let list = entries::list(&pool, tenant, case).await.unwrap();
    assert_eq!(list[0].version.entry, by_document);

    // Neither: the database refuses it, whatever the caller checked.
    let untraceable = Entry {
        reference: None,
        description: None,
        ..expense()
    };
    assert!(!untraceable.is_traceable());
    let id = entries::new_id(&pool).await.unwrap();
    let refused = entries::create(&pool, tenant, case, id, &untraceable).await;
    assert!(refused.is_err());
}

#[sqlx::test]
async fn a_table_corrects_and_cancels_saved_entries_with_its_new_rows(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let ids = entries::new_ids(&pool, 3).await.unwrap();
    let first = vec![(ids[0], receipt()), (ids[1], expense())];
    let stored = entries::save_table(&pool, tenant, case, &first, &[]).await;
    assert_eq!(stored.unwrap(), TableSaved::Yes);

    let corrected = Entry {
        amount: PaymentAmount::new(Eur::from_cents(2_900_000)).unwrap(),
        ..receipt()
    };
    let changes = vec![
        Change::Correct {
            id: ids[0],
            based_on: 1,
            entry: corrected.clone(),
        },
        Change::Cancel {
            id: ids[1],
            based_on: 1,
        },
    ];
    let new = vec![(ids[2], expense())];
    let saved = entries::save_table(&pool, tenant, case, &new, &changes).await;
    assert_eq!(saved.unwrap(), TableSaved::Yes);

    let list = entries::list(&pool, tenant, case).await.unwrap();
    let find = |id| list.iter().find(|current| current.id == id).unwrap();
    assert_eq!(find(ids[0]).version.number, 2);
    assert_eq!(find(ids[0]).version.entry, corrected);
    assert!(find(ids[1]).version.cancelled);
    assert_eq!(
        find(ids[1]).version.entry,
        expense(),
        "a cancellation keeps the values"
    );
    assert_eq!(find(ids[2]).version.number, 1);

    // The same table sent again stores nothing more.
    let again = entries::save_table(&pool, tenant, case, &new, &changes).await;
    assert_eq!(again.unwrap(), TableSaved::Yes);
    let list = entries::list(&pool, tenant, case).await.unwrap();
    assert_eq!(list.len(), 3);
    assert!(list.iter().all(|current| current.version.number <= 2));
}

#[sqlx::test]
async fn an_entry_changed_elsewhere_stops_the_whole_table(pool: PgPool) {
    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let case = new_case(&pool, tenant).await;
    let ids = entries::new_ids(&pool, 2).await.unwrap();
    let stored = entries::save_table(&pool, tenant, case, &[(ids[0], receipt())], &[]).await;
    assert_eq!(stored.unwrap(), TableSaved::Yes);
    // Another tab corrects it meanwhile.
    let elsewhere = Entry {
        amount: PaymentAmount::new(Eur::from_cents(100)).unwrap(),
        ..receipt()
    };
    let saved = entries::correct(&pool, tenant, case, ids[0], 1, &elsewhere).await;
    assert_eq!(saved.unwrap(), Saved::Yes);

    let changes = vec![Change::Cancel {
        id: ids[0],
        based_on: 1,
    }];
    let new = vec![(ids[1], expense())];
    let refused = entries::save_table(&pool, tenant, case, &new, &changes).await;
    assert_eq!(refused.unwrap(), TableSaved::Changed(vec![ids[0]]));
    let list = entries::list(&pool, tenant, case).await.unwrap();
    assert_eq!(list.len(), 1, "the new row isn't stored either");
    assert!(!list[0].version.cancelled);

    // An entry of another case can't be changed through this one.
    let other = new_case(&pool, tenant).await;
    let foreign = entries::save_table(&pool, tenant, other, &[], &changes).await;
    assert_eq!(foreign.unwrap(), TableSaved::Changed(vec![ids[0]]));
}

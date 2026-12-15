use std::process::Command;

fn run(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_steuerwork"))
        .args(args)
        .output()
        .expect("binary runs")
}

#[test]
fn without_arguments_shows_source_link() {
    let out = run(&[]);
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("Quelltext: https://github.com/steuerwork/steuerwork"));
}

#[test]
fn version_flag_prints_package_version() {
    let out = run(&["--version"]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("steuerwork {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn help_flag_shows_usage_and_source_link() {
    let out = run(&["--help"]);
    assert!(out.status.success());
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("Aufruf: steuerwork"));
    assert!(stdout.contains("Quelltext:"));
}

#[test]
fn unknown_argument_fails_with_usage() {
    let out = run(&["--frobnicate"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8(out.stderr).unwrap().contains("Aufruf:"));
}

#[test]
fn serve_refuses_addresses_reachable_from_the_network() {
    let out = run(&["serve", "--listen", "0.0.0.0:8080"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8(out.stderr).unwrap().contains("Loopback"));
}

#[test]
fn serve_refuses_an_invalid_address() {
    let out = run(&["serve", "--listen", "irgendwo"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("Ungültige Adresse")
    );
}

fn run_with_env(args: &[&str], env: &[(&str, &str)]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_steuerwork"))
        .args(args)
        .env_remove("STEUERWORK_LISTEN")
        .env_remove("STEUERWORK_IN_CONTAINER")
        .env_remove("STEUERWORK_PUBLIC_PORT")
        .env_remove("STEUERWORK_DATABASE_URL")
        .envs(env.iter().copied())
        .output()
        .expect("binary runs")
}

#[test]
fn listen_address_can_come_from_the_environment() {
    let out = run_with_env(&["serve"], &[("STEUERWORK_LISTEN", "0.0.0.0:8080")]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8(out.stderr).unwrap().contains("Loopback"));
}

#[test]
fn in_a_container_all_interfaces_are_allowed() {
    // Gets past the address check and stops at the missing database.
    let out = run_with_env(
        &["serve", "--listen", "0.0.0.0:8080"],
        &[("STEUERWORK_IN_CONTAINER", "true")],
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("STEUERWORK_DATABASE_URL fehlt")
    );
}

#[test]
fn even_in_a_container_one_outside_address_is_refused() {
    let out = run_with_env(
        &["serve", "--listen", "192.168.1.10:8080"],
        &[("STEUERWORK_IN_CONTAINER", "true")],
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8(out.stderr).unwrap().contains("Loopback"));
}

#[test]
fn unclear_settings_are_refused() {
    for (name, value) in [
        ("STEUERWORK_IN_CONTAINER", "yes"),
        ("STEUERWORK_PUBLIC_PORT", "achtzig"),
        ("STEUERWORK_PUBLIC_PORT", "0"),
    ] {
        let out = run_with_env(&["serve"], &[(name, value)]);
        assert_eq!(out.status.code(), Some(2), "{name}={value}");
        assert!(String::from_utf8(out.stderr).unwrap().contains(name));
    }
}

#[test]
fn healthcheck_fails_without_a_running_server() {
    // Port 9 (discard) has no SteuerWork server.
    let out = run_with_env(&["healthcheck"], &[("STEUERWORK_LISTEN", "127.0.0.1:9")]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn a_malformed_database_url_fails_at_once() {
    let started = std::time::Instant::now();
    let out = run_with_env(
        &["serve", "--listen", "127.0.0.1:0"],
        &[(
            "STEUERWORK_DATABASE_URL",
            "postgres://steuerwork@/steuerwork",
        )],
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("STEUERWORK_DATABASE_URL ist ungültig")
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

/// The URL of the database `pool` is connected to, for the binary.
async fn url_of(pool: &sqlx::PgPool) -> String {
    let name: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(pool)
        .await
        .unwrap();
    let base = std::env::var("DATABASE_URL").unwrap();
    let server = &base[..base.rfind('/').unwrap()];
    format!("{server}/{name}")
}

#[sqlx::test]
async fn reset_password_prints_a_new_one_that_signs_in(pool: sqlx::PgPool) {
    use steuerwork::auth::{self, DisplayName, Username};
    use steuerwork::persistence::{self, accounts};

    let tenant = persistence::single_tenant(&pool).await.unwrap();
    let erika = Username::parse("erika").unwrap();
    let old = auth::hash_password("das alte passwort").unwrap();
    accounts::create(
        &pool,
        &erika,
        &DisplayName::parse("Erika").unwrap(),
        Some(&old),
        tenant,
        accounts::Role::Owner,
    )
    .await
    .unwrap();
    let url = url_of(&pool).await;
    let out = tokio::task::spawn_blocking(move || {
        run_with_env(
            &["reset-password", "Erika"],
            &[("STEUERWORK_DATABASE_URL", &url)],
        )
    })
    .await
    .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let password = stdout
        .lines()
        .map(str::trim)
        .find(|line| line.len() == 29 && line.matches('-').count() == 5)
        .unwrap_or_else(|| panic!("{stdout}"));
    let (_, hash) = accounts::password(&pool, &erika).await.unwrap().unwrap();
    assert!(auth::verify_password(password, &hash));
    assert!(!auth::verify_password("das alte passwort", &hash));

    let url = url_of(&pool).await;
    let out = tokio::task::spawn_blocking(move || {
        run_with_env(
            &["reset-password", "niemand"],
            &[("STEUERWORK_DATABASE_URL", &url)],
        )
    })
    .await
    .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("Kein Konto")
    );
}

#[sqlx::test]
async fn a_database_from_a_newer_version_is_left_alone(pool: sqlx::PgPool) {
    let newer = steuerwork::persistence::known_schema() + 1;
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) \
         VALUES ($1, 'from a newer version', true, '\\x00', 0)",
    )
    .bind(newer)
    .execute(&pool)
    .await
    .unwrap();
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
        .fetch_one(&pool)
        .await
        .unwrap();

    for args in [
        &["serve", "--listen", "127.0.0.1:0"][..],
        &["reset-password", "erika"][..],
    ] {
        let url = url_of(&pool).await;
        let out = tokio::task::spawn_blocking(move || {
            run_with_env(args, &[("STEUERWORK_DATABASE_URL", &url)])
        })
        .await
        .unwrap();
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(
            stderr.contains("neueren SteuerWork-Version")
                && stderr.contains(&format!("Schemaversion {newer}")),
            "{args:?}: {stderr}"
        );
        assert!(
            String::from_utf8(out.stdout).unwrap().is_empty(),
            "{args:?}"
        );
    }
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(before, after);
}

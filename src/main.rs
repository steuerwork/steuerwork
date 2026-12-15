use std::io::Write;
use std::net::SocketAddr;
use std::process::ExitCode;
use std::time::Duration;

use sqlx::PgPool;
use steuerwork::auth::{self, SetupCode, Username};
use steuerwork::persistence::{self, accounts};
use steuerwork::web::{self, AppState, Host, ListenError, Origins};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const USAGE: &str = "Aufruf: steuerwork [--version | --help]\n       \
                     steuerwork serve [--listen ADRESSE:PORT]\n       \
                     steuerwork healthcheck\n       \
                     steuerwork reset-password BENUTZERNAME\n\
                     \n\
                     Umgebungsvariablen:\n  \
                     STEUERWORK_DATABASE_URL    PostgreSQL-Verbindung, zum Beispiel\n                             \
                     postgres://steuerwork@localhost/steuerwork?host=/run/postgresql\n  \
                     STEUERWORK_LISTEN          Adresse wie bei --listen (Standard 127.0.0.1:8080)\n  \
                     STEUERWORK_IN_CONTAINER    true: im Container auf allen Schnittstellen\n                             \
                     lauschen (0.0.0.0); der Port darf auf dem Host nur an\n                             \
                     Loopback veröffentlicht sein\n  \
                     STEUERWORK_PUBLIC_PORT     Port, unter dem der Browser SteuerWork erreicht,\n                             \
                     falls er vom Port in STEUERWORK_LISTEN abweicht\n  \
                     STEUERWORK_SETUP_CODE      Einrichtungscode für das erste Konto, statt eines\n                             \
                     zufälligen (etwa für automatische Installationen)\n";

/// The environment variable with a fixed setup code.
const SETUP_CODE: &str = "STEUERWORK_SETUP_CODE";

/// The environment variable that names the database.
const DATABASE_URL: &str = "STEUERWORK_DATABASE_URL";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    match args.as_slice() {
        ["serve"] => with_config(None, serve),
        ["serve", "--listen", listen] => with_config(Some(listen), serve),
        ["healthcheck"] => with_config(None, healthcheck),
        ["reset-password", username] => reset_password(username),
        _ => print_info(&args),
    }
}

fn print_info(args: &[&str]) -> ExitCode {
    let mut stdout = std::io::stdout().lock();
    let result = match args {
        [] => stdout.write_all(steuerwork::about().as_bytes()),
        ["--version" | "-V"] => writeln!(stdout, "steuerwork {}", steuerwork::VERSION),
        ["--help" | "-h"] => write!(stdout, "{}\n{USAGE}", steuerwork::about()),
        _ => {
            eprint!("Unbekannte Argumente.\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// Where the server listens and under which port browsers reach it.
struct Config {
    listen: SocketAddr,
    public_port: u16,
}

/// Reads the configuration from `listen` (the `--listen` option) and the
/// environment, then runs `command` with it. Invalid settings exit with 2.
fn with_config(listen: Option<&str>, command: fn(Config) -> ExitCode) -> ExitCode {
    let from_env = std::env::var("STEUERWORK_LISTEN").ok();
    let listen = listen
        .or(from_env.as_deref())
        .unwrap_or(web::DEFAULT_LISTEN);

    let host = match std::env::var("STEUERWORK_IN_CONTAINER").as_deref() {
        Ok("true") => Host::Container,
        Ok("false") | Err(_) => Host::Machine,
        Ok(other) => {
            eprintln!("STEUERWORK_IN_CONTAINER muss true oder false sein, nicht {other}.");
            return ExitCode::from(2);
        }
    };

    let listen = match web::listen_address(listen, host) {
        Ok(addr) => addr,
        Err(ListenError::Invalid) => {
            eprintln!(
                "Ungültige Adresse: {listen}. Beispiel: {}",
                web::DEFAULT_LISTEN
            );
            return ExitCode::from(2);
        }
        Err(ListenError::NotLoopback) => {
            eprintln!(
                "Adresse {listen} ist aus dem Netz erreichbar. Ohne Anmeldung und TLS \
                 ist nur eine Loopback-Adresse wie {} erlaubt.",
                web::DEFAULT_LISTEN
            );
            return ExitCode::from(2);
        }
    };

    let public_port = match std::env::var("STEUERWORK_PUBLIC_PORT") {
        Err(_) => listen.port(),
        Ok(text) => match text.parse() {
            Ok(port) if port != 0 => port,
            _ => {
                eprintln!("STEUERWORK_PUBLIC_PORT ist keine Portnummer: {text}");
                return ExitCode::from(2);
            }
        },
    };

    command(Config {
        listen,
        public_port,
    })
}

fn runtime() -> Option<tokio::runtime::Runtime> {
    match tokio::runtime::Runtime::new() {
        Ok(runtime) => Some(runtime),
        Err(err) => {
            eprintln!("Laufzeitumgebung lässt sich nicht starten: {err}");
            None
        }
    }
}

fn serve(config: Config) -> ExitCode {
    let Ok(database_url) = std::env::var(DATABASE_URL) else {
        eprintln!(
            "{DATABASE_URL} fehlt. Ohne Datenbank kann SteuerWork nichts speichern.\n\n{USAGE}"
        );
        return ExitCode::from(2);
    };
    let Some(runtime) = runtime() else {
        return ExitCode::FAILURE;
    };

    runtime.block_on(async {
        let Some(pool) = connect(&database_url).await else {
            return ExitCode::FAILURE;
        };
        if !schema_known(&pool).await {
            return ExitCode::FAILURE;
        }
        match persistence::migrate(&pool).await {
            Ok(()) => {}
            // Another, newer instance migrated in the meantime.
            Err(sqlx::migrate::MigrateError::VersionMissing(version)) => {
                refuse_newer_schema(version);
                return ExitCode::FAILURE;
            }
            Err(err) => {
                eprintln!("Datenbankschema lässt sich nicht aktualisieren: {err}");
                return ExitCode::FAILURE;
            }
        }
        let state = AppState::new(pool);

        let state = match accounts::any(state.pool()).await {
            Ok(true) => state,
            Ok(false) => match std::env::var(SETUP_CODE) {
                Ok(text) if !text.trim().is_empty() => {
                    println!("Noch kein Konto: Einrichtungscode aus {SETUP_CODE}.");
                    state.with_setup_code(SetupCode::from_text(&text))
                }
                _ => match SetupCode::generate() {
                    Ok((text, code)) => {
                        println!(
                            "Noch kein Konto. Im Browser zur Einrichtung diesen Code eingeben:\n\n    {text}\n\nEr gilt bis zum nächsten Neustart."
                        );
                        state.with_setup_code(code)
                    }
                    Err(err) => {
                        eprintln!("Zufallsquelle nicht verfügbar: {err}");
                        return ExitCode::FAILURE;
                    }
                },
            },
            Err(err) => {
                eprintln!("Datenbankfehler: {err}");
                return ExitCode::FAILURE;
            }
        };

        let listener = match tokio::net::TcpListener::bind(config.listen).await {
            Ok(listener) => listener,
            Err(err) => {
                eprintln!("Adresse {} lässt sich nicht belegen: {err}", config.listen);
                return ExitCode::FAILURE;
            }
        };
        let local = listener.local_addr().unwrap_or(config.listen);
        println!("SteuerWork lauscht auf {local}.");
        println!(
            "Im Browser: http://localhost:{}/ (beenden mit Strg+C)",
            config.public_port
        );
        let origins = Origins::loopback(config.public_port);
        match web::serve(listener, origins, state).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("Server beendet mit Fehler: {err}");
                ExitCode::FAILURE
            }
        }
    })
}

/// Gives an account a new random password, prints it, and ends the
/// account's sessions: the way back in for someone who forgot theirs.
fn reset_password(username: &str) -> ExitCode {
    let Ok(username) = Username::parse(username) else {
        eprintln!("Ungültiger Benutzername: {username}");
        return ExitCode::from(2);
    };
    let Ok(database_url) = std::env::var(DATABASE_URL) else {
        eprintln!("{DATABASE_URL} fehlt.\n\n{USAGE}");
        return ExitCode::from(2);
    };
    let Some(runtime) = runtime() else {
        return ExitCode::FAILURE;
    };
    runtime.block_on(async {
        let Some(pool) = connect(&database_url).await else {
            return ExitCode::FAILURE;
        };
        if !schema_known(&pool).await {
            return ExitCode::FAILURE;
        }
        let Ok(password) = auth::generate_password() else {
            eprintln!("Zufallsquelle nicht verfügbar.");
            return ExitCode::FAILURE;
        };
        let Ok(hash) = auth::hash_password(&password) else {
            eprintln!("Passwort lässt sich nicht verschlüsseln.");
            return ExitCode::FAILURE;
        };
        match accounts::set_password(&pool, &username, &hash).await {
            Ok(true) => {
                println!(
                    "Neues Passwort für {}:\n\n    {password}\n\nAlle bisherigen Anmeldungen sind beendet.",
                    username.as_str()
                );
                ExitCode::SUCCESS
            }
            Ok(false) => {
                eprintln!("Kein Konto mit dem Benutzernamen {}.", username.as_str());
                ExitCode::FAILURE
            }
            Err(err) => {
                eprintln!("Datenbankfehler: {err}");
                ExitCode::FAILURE
            }
        }
    })
}

/// Whether this binary knows every schema version applied to the
/// database. A database that a newer SteuerWork has migrated is refused
/// with an explanation: its data may no longer mean what this version
/// thinks it means.
async fn schema_known(pool: &PgPool) -> bool {
    match persistence::unknown_schema(pool).await {
        Ok(None) => true,
        Ok(Some(version)) => {
            refuse_newer_schema(version);
            false
        }
        Err(err) => {
            eprintln!("Datenbankfehler: {err}");
            false
        }
    }
}

fn refuse_newer_schema(version: i64) {
    eprintln!(
        "Die Datenbank wurde schon von einer neueren SteuerWork-Version aktualisiert \
         (Schemaversion {version}, diese Version kennt bis {}). Mit dieser Version \
         bleibt sie unberührt; dafür die neuere Version starten.",
        persistence::known_schema()
    );
}

/// Connects to the database, waiting for it to come up.
///
/// In a container setup the database often starts at the same time as
/// SteuerWork, so failed attempts are retried with growing pauses for
/// about two minutes before giving up.
async fn connect(url: &str) -> Option<PgPool> {
    let mut pause = Duration::from_millis(500);
    let mut waited = Duration::ZERO;
    loop {
        match persistence::connect(url).await {
            Ok(pool) => return Some(pool),
            // A malformed URL won't improve by waiting.
            Err(err @ sqlx::Error::Configuration(_)) => {
                eprintln!("{DATABASE_URL} ist ungültig: {err}");
                return None;
            }
            Err(err) if waited < Duration::from_secs(120) => {
                eprintln!(
                    "Datenbank nicht erreichbar ({err}). Neuer Versuch in {} ms.",
                    pause.as_millis()
                );
                tokio::time::sleep(pause).await;
                waited += pause;
                pause = (pause * 2).min(Duration::from_secs(10));
            }
            Err(err) => {
                eprintln!("Datenbank nicht erreichbar: {err}");
                return None;
            }
        }
    }
}

/// Asks the running server whether it is ready, for container health
/// checks: the runtime image has no shell or HTTP client.
fn healthcheck(config: Config) -> ExitCode {
    let Some(runtime) = runtime() else {
        return ExitCode::FAILURE;
    };
    // A server listening on all interfaces is reachable on loopback too.
    let target = if config.listen.ip().is_unspecified() {
        let loopback = match config.listen {
            SocketAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
            SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
        };
        SocketAddr::new(loopback, config.listen.port())
    } else {
        config.listen
    };
    let request = format!(
        "GET /readyz HTTP/1.1\r\nHost: localhost:{}\r\nConnection: close\r\n\r\n",
        config.public_port
    );

    let result = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), async {
            let mut stream = tokio::net::TcpStream::connect(target).await?;
            stream.write_all(request.as_bytes()).await?;
            let mut response = Vec::new();
            stream.read_to_end(&mut response).await?;
            Ok::<_, std::io::Error>(response)
        })
        .await
    });
    match result {
        Ok(Ok(response)) if response.starts_with(b"HTTP/1.1 200 ") => ExitCode::SUCCESS,
        Ok(Ok(response)) => {
            let status_line = response.split(|&byte| byte == b'\r').next().unwrap_or(&[]);
            eprintln!("Nicht bereit: {}", String::from_utf8_lossy(status_line));
            ExitCode::FAILURE
        }
        Ok(Err(err)) => {
            eprintln!("Server nicht erreichbar unter {target}: {err}");
            ExitCode::FAILURE
        }
        Err(_) => {
            eprintln!("Server antwortet nicht innerhalb von 5 Sekunden.");
            ExitCode::FAILURE
        }
    }
}

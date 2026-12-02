use std::io::Write;
use std::process::ExitCode;
use std::time::Duration;

use sqlx::PgPool;
use steuerwork::persistence::{self, SingleTenantError};
use steuerwork::web::{self, AppState, ListenError};

const USAGE: &str = "Aufruf: steuerwork [--version | --help]\n       \
                     steuerwork serve [--listen ADRESSE:PORT]\n\
                     \n\
                     Umgebungsvariablen:\n  \
                     STEUERWORK_DATABASE_URL  PostgreSQL-Verbindung, zum Beispiel\n                           \
                     postgres://steuerwork@/steuerwork?host=/run/postgresql\n";

/// The environment variable that names the database.
const DATABASE_URL: &str = "STEUERWORK_DATABASE_URL";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    match args.as_slice() {
        ["serve"] => serve(web::DEFAULT_LISTEN),
        ["serve", "--listen", listen] => serve(listen),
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

fn serve(listen: &str) -> ExitCode {
    let addr = match web::listen_address(listen) {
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

    let Ok(database_url) = std::env::var(DATABASE_URL) else {
        eprintln!(
            "{DATABASE_URL} fehlt. Ohne Datenbank kann SteuerWork nichts speichern.\n\n{USAGE}"
        );
        return ExitCode::from(2);
    };

    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("Laufzeitumgebung lässt sich nicht starten: {err}");
            return ExitCode::FAILURE;
        }
    };

    runtime.block_on(async {
        let Some(pool) = connect(&database_url).await else {
            return ExitCode::FAILURE;
        };
        if let Err(err) = persistence::migrate(&pool).await {
            eprintln!("Datenbankschema lässt sich nicht aktualisieren: {err}");
            return ExitCode::FAILURE;
        }
        let state = match AppState::single_tenant(pool).await {
            Ok(state) => state,
            Err(SingleTenantError::Database(err)) => {
                eprintln!("Datenbankfehler: {err}");
                return ExitCode::FAILURE;
            }
            Err(SingleTenantError::NotSingle(count)) => {
                eprintln!(
                    "Die Datenbank enthält {count} Mandanten. Diese Version unterstützt \
                     nur genau einen."
                );
                return ExitCode::FAILURE;
            }
        };

        let listener = match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => listener,
            Err(err) => {
                eprintln!("Adresse {addr} lässt sich nicht belegen: {err}");
                return ExitCode::FAILURE;
            }
        };
        let local = listener.local_addr().unwrap_or(addr);
        println!("SteuerWork läuft unter http://{local}/ (beenden mit Strg+C)");
        match web::serve(listener, state).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("Server beendet mit Fehler: {err}");
                ExitCode::FAILURE
            }
        }
    })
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
            Err(err) if waited < Duration::from_secs(120) => {
                eprintln!(
                    "Datenbank nicht erreichbar ({err}). Neuer Versuch in {} s.",
                    pause.as_secs_f32()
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

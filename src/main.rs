use std::io::Write;
use std::process::ExitCode;

use steuerwork::web::{self, ListenError};

const USAGE: &str = "Aufruf: steuerwork [--version | --help]\n       \
                     steuerwork serve [--listen ADRESSE:PORT]\n";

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

    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("Laufzeitumgebung lässt sich nicht starten: {err}");
            return ExitCode::FAILURE;
        }
    };

    runtime.block_on(async {
        let listener = match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => listener,
            Err(err) => {
                eprintln!("Adresse {addr} lässt sich nicht belegen: {err}");
                return ExitCode::FAILURE;
            }
        };
        let local = listener.local_addr().unwrap_or(addr);
        println!("SteuerWork läuft unter http://{local}/ (beenden mit Strg+C)");
        match web::serve(listener).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("Server beendet mit Fehler: {err}");
                ExitCode::FAILURE
            }
        }
    })
}

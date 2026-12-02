use std::io::Write;
use std::process::ExitCode;

const USAGE: &str = "Aufruf: steuerwork [--version | --help]\n";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut stdout = std::io::stdout().lock();

    let result = match args.as_slice() {
        [] => stdout.write_all(steuerwork::about().as_bytes()),
        [flag] if flag == "--version" || flag == "-V" => {
            writeln!(stdout, "steuerwork {}", steuerwork::VERSION)
        }
        [flag] if flag == "--help" || flag == "-h" => {
            write!(stdout, "{}\n{USAGE}", steuerwork::about())
        }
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

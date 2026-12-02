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

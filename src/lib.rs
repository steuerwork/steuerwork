//! SteuerWork: a German-first, self-hosted tax preparation workbench.
//!
//! It works out the EÜR profit of a narrow scope, but no tax, and transmits
//! nothing.

pub mod auth;
pub mod domain;
pub mod german;
pub mod import;
pub mod persistence;
pub mod tax;
pub mod web;

/// Released version of this program.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// SPDX identifier of the project licence.
pub const LICENSE: &str = env!("CARGO_PKG_LICENSE");

/// Where users can obtain the complete corresponding source code.
///
/// The AGPL requires offering the source to everyone who interacts with
/// the program, including over a network, so every user-facing surface
/// shows this link.
pub const SOURCE_URL: &str = env!("CARGO_PKG_REPOSITORY");

/// The text the program shows about itself, in German.
pub fn about() -> String {
    format!(
        "SteuerWork {VERSION}\n\
         Lizenz: {LICENSE}\n\
         Quelltext: {SOURCE_URL}\n\
         \n\
         Frühe Entwicklungsversion: berechnet keine Steuern und übermittelt nichts.\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn about_names_licence_and_source() {
        let text = about();
        assert!(text.contains("AGPL-3.0-only"));
        assert!(text.contains("https://github.com/steuerwork/steuerwork"));
    }

    #[test]
    fn about_states_preview_limits() {
        assert!(about().contains("berechnet keine Steuern und übermittelt nichts"));
    }
}

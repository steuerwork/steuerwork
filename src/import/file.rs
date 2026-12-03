//! What is kept of an uploaded file besides its rows: its name and a hash
//! of its bytes.

use sha2::{Digest, Sha256};

/// The name of an uploaded file as it is shown and stored.
///
/// The name comes from the client and is only a label: it is never used
/// as a path. Cleaning keeps the last path component, drops control and
/// bidirectional formatting characters (which could make a name read
/// differently from what it is), collapses whitespace and keeps at most
/// [`FileName::MAX_CHARS`] characters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileName(String);

impl FileName {
    pub const MAX_CHARS: usize = 255;

    /// Stands in for a name that is empty after cleaning.
    const UNNAMED: &str = "Datei ohne Namen";

    pub fn clean(raw: &str) -> Self {
        let last = raw.rsplit(['/', '\\']).next().unwrap_or_default();
        let kept: String = last
            .chars()
            .filter(|&c| !c.is_control() && !is_bidi_formatting(c))
            .collect();
        let name: String = kept
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(Self::MAX_CHARS)
            .collect();
        let name = name.trim_end();
        if name.is_empty() {
            Self(Self::UNNAMED.to_owned())
        } else {
            Self(name.to_owned())
        }
    }

    /// A name as stored, which was cleaned before it was stored.
    pub fn from_stored(name: String) -> Self {
        Self(name)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_bidi_formatting(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// An uploaded file as recorded with its batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFile {
    pub name: FileName,
    /// SHA-256 of the file's bytes as uploaded.
    pub sha256: [u8; 32],
}

impl SourceFile {
    pub fn new(name: FileName, bytes: &[u8]) -> Self {
        Self {
            name,
            sha256: Sha256::digest(bytes).into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_keep_only_their_last_component() {
        assert_eq!(FileName::clean("umsaetze.csv").as_str(), "umsaetze.csv");
        assert_eq!(FileName::clean("C:\\Bank\\2026.csv").as_str(), "2026.csv");
        assert_eq!(FileName::clean("../../etc/passwd").as_str(), "passwd");
    }

    #[test]
    fn control_and_bidi_characters_and_extra_whitespace_are_dropped() {
        assert_eq!(
            FileName::clean("  Konto\tauszug\n  März\u{202E}vsc.exe ").as_str(),
            "Kontoauszug Märzvsc.exe"
        );
        assert_eq!(FileName::clean("a\u{2066}b\u{200F}c").as_str(), "abc");
    }

    #[test]
    fn empty_names_get_a_stand_in_and_long_names_are_cut() {
        assert_eq!(FileName::clean("").as_str(), "Datei ohne Namen");
        assert_eq!(FileName::clean("dir/").as_str(), "Datei ohne Namen");
        assert_eq!(FileName::clean(" \u{202E} ").as_str(), "Datei ohne Namen");
        let long = format!("{}.csv", "ä".repeat(300));
        let name = FileName::clean(&long);
        assert_eq!(name.as_str().chars().count(), FileName::MAX_CHARS);
        assert!(name.as_str().chars().all(|c| c == 'ä'));
    }

    #[test]
    fn the_hash_is_sha256_of_the_bytes() {
        // SHA-256 of "abc" from FIPS 180-2, appendix B.1.
        let file = SourceFile::new(FileName::clean("a.csv"), b"abc");
        let hex: String = file.sha256.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}

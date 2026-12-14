//! Who may sign in: user names, passwords, session tokens and the
//! one-time setup code.
//!
//! Nothing here touches the database or the web. Passwords are hashed
//! with argon2id at the parameters OWASP recommends; tokens and the setup
//! code come from the operating system's random source and are kept only
//! as SHA-256 hashes.

use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// A login name: 3 to 40 lowercase letters, digits, `.`, `-` or `_`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Username(String);

/// Why a text is not a user name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsernameError {
    Empty,
    TooShort,
    TooLong,
    /// A character other than a–z, 0–9, `.`, `-` and `_`.
    Characters,
}

impl Username {
    pub const MIN_CHARS: usize = 3;
    pub const MAX_CHARS: usize = 40;

    /// Reads a user name, trimmed and lowercased, so „Erika“ and „erika“
    /// are the same account.
    pub fn parse(text: &str) -> Result<Self, UsernameError> {
        let name = text.trim().to_lowercase();
        let chars = name.chars().count();
        if name.is_empty() {
            Err(UsernameError::Empty)
        } else if !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
        {
            Err(UsernameError::Characters)
        } else if chars < Self::MIN_CHARS {
            Err(UsernameError::TooShort)
        } else if chars > Self::MAX_CHARS {
            Err(UsernameError::TooLong)
        } else {
            Ok(Self(name))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The name shown for an account, such as „Erika“.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayName(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayNameError {
    Empty,
    TooLong,
}

impl DisplayName {
    pub const MAX_CHARS: usize = 60;

    pub fn parse(text: &str) -> Result<Self, DisplayNameError> {
        let name = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            Err(DisplayNameError::Empty)
        } else if name.chars().count() > Self::MAX_CHARS {
            Err(DisplayNameError::TooLong)
        } else {
            Ok(Self(name))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Why a new password is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasswordError {
    TooShort,
    TooLong,
    /// The password is the user name.
    IsUsername,
    /// One of the most common passwords.
    Common,
}

/// The fewest characters a new password may have. Length protects more
/// than rules about character classes, which NIST advises against.
pub const PASSWORD_MIN_CHARS: usize = 12;

/// The most bytes a password may have, so hashing a huge one costs no
/// more than a normal one.
pub const PASSWORD_MAX_BYTES: usize = 1024;

/// A few common passwords of twelve or more characters, which length
/// alone would let through.
const COMMON: [&str; 12] = [
    "123456789012",
    "1234567890123",
    "passwort1234",
    "password1234",
    "qwertzuiopü",
    "qwertyuiopas",
    "steuerwork123",
    "steuerwork2026",
    "hallohallo12",
    "000000000000",
    "111111111111",
    "aaaaaaaaaaaa",
];

/// Checks a new password for the account `username`.
pub fn check_new_password(password: &str, username: &Username) -> Result<(), PasswordError> {
    let lower = password.to_lowercase();
    if password.chars().count() < PASSWORD_MIN_CHARS {
        Err(PasswordError::TooShort)
    } else if password.len() > PASSWORD_MAX_BYTES {
        Err(PasswordError::TooLong)
    } else if lower == username.as_str() {
        Err(PasswordError::IsUsername)
    } else if COMMON.contains(&lower.as_str()) {
        Err(PasswordError::Common)
    } else {
        Ok(())
    }
}

fn hasher() -> Argon2<'static> {
    let params = Params::new(
        Params::DEFAULT_M_COST,
        Params::DEFAULT_T_COST,
        Params::DEFAULT_P_COST,
        None,
    )
    .unwrap_or_else(|_| unreachable!("the default parameters are valid"));
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

/// Hashes a password for storage, as a PHC string with a random salt.
/// Slow on purpose; call it off the async runtime.
pub fn hash_password(password: &str) -> Result<String, argon2::password_hash::Error> {
    Ok(hasher().hash_password(password.as_bytes())?.to_string())
}

/// Whether `password` matches the stored PHC string `hash`. A malformed
/// hash never matches. Slow on purpose; call it off the async runtime.
pub fn verify_password(password: &str, hash: &str) -> bool {
    if password.len() > PASSWORD_MAX_BYTES {
        return false;
    }
    PasswordHash::new(hash)
        .is_ok_and(|hash| hasher().verify_password(password.as_bytes(), &hash).is_ok())
}

/// A hash of a password nobody knows, verified when a user name doesn't
/// exist, so a login takes as long whether the name exists or not.
pub fn dummy_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| {
        let mut bytes = [0; 32];
        let secret = getrandom::fill(&mut bytes)
            .map(|()| URL_SAFE_NO_PAD.encode(bytes))
            .unwrap_or_default();
        hash_password(&secret).unwrap_or_default()
    })
}

/// A new random password for someone who forgot theirs: 120 bits as
/// 24 lowercase letters and digits in groups of four („k7m2-…“), without
/// look-alikes such as 0/o or 1/l.
pub fn generate_password() -> Result<String, getrandom::Error> {
    const ALPHABET: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut bytes = [0; 24];
    getrandom::fill(&mut bytes)?;
    let chars: Vec<char> = bytes
        .iter()
        .map(|byte| char::from(ALPHABET[usize::from(byte % 32)]))
        .collect();
    Ok(chars
        .chunks(4)
        .map(|chunk| chunk.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join("-"))
}

/// A secret handed to the browser: a session token, 256 random bits.
pub struct Token {
    /// What the browser keeps, in URL-safe base64.
    pub text: String,
    /// What the server stores.
    pub hash: [u8; 32],
}

impl Token {
    pub fn generate() -> Result<Self, getrandom::Error> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes)?;
        let text = URL_SAFE_NO_PAD.encode(bytes);
        let hash = token_hash(&text);
        Ok(Self { text, hash })
    }
}

/// The stored form of a token the browser sent.
pub fn token_hash(text: &str) -> [u8; 32] {
    Sha256::digest(text.as_bytes()).into()
}

/// The token every form of a session carries, so a form that another
/// site makes the browser send is refused: that site can read neither the
/// session cookie nor the page. Derived from the session's own token, so
/// nothing more is stored, and different for every session.
pub fn csrf_token(session: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"steuerwork csrf v1\n");
    hasher.update(session.as_bytes());
    URL_SAFE_NO_PAD.encode(hasher.finalize())
}

/// Whether `sent` is the form token of `session`. Takes the same time
/// wherever the two differ.
pub fn csrf_matches(session: &str, sent: &str) -> bool {
    let expected: [u8; 32] = Sha256::digest(csrf_token(session).as_bytes()).into();
    let sent: [u8; 32] = Sha256::digest(sent.as_bytes()).into();
    same(&expected, &sent)
}

fn same(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter()
        .zip(b)
        .fold(0, |difference, (x, y)| difference | (x ^ y))
        == 0
}

/// The one-time code that proves the person setting up the first account
/// can see the server's output.
pub struct SetupCode {
    hash: [u8; 32],
}

impl SetupCode {
    /// A new code, 128 random bits as 32 hex digits in groups of four
    /// („3F9A-…“), and the code to check it against.
    pub fn generate() -> Result<(String, Self), getrandom::Error> {
        let mut bytes = [0; 16];
        getrandom::fill(&mut bytes)?;
        let hex: String = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
        let text = hex
            .as_bytes()
            .chunks(4)
            .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
            .collect::<Vec<_>>()
            .join("-");
        let code = Self::from_text(&text);
        Ok((text, code))
    }

    /// The code for a known text, such as one the operator configured.
    pub fn from_text(text: &str) -> Self {
        Self {
            hash: Sha256::digest(normalise_code(text).as_bytes()).into(),
        }
    }

    /// Whether `entered` is this code, ignoring case, spaces and dashes.
    /// The comparison takes the same time wherever the texts differ.
    pub fn matches(&self, entered: &str) -> bool {
        let entered: [u8; 32] = Sha256::digest(normalise_code(entered).as_bytes()).into();
        same(&entered, &self.hash)
    }
}

fn normalise_code(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect::<String>()
        .to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_names_are_lowercase_and_limited() {
        assert_eq!(Username::parse(" Erika ").unwrap().as_str(), "erika");
        assert_eq!(Username::parse("e.m-1_x").unwrap().as_str(), "e.m-1_x");
        assert_eq!(Username::parse("  "), Err(UsernameError::Empty));
        assert_eq!(Username::parse("ab"), Err(UsernameError::TooShort));
        assert_eq!(
            Username::parse(&"a".repeat(41)),
            Err(UsernameError::TooLong)
        );
        assert!(Username::parse(&"a".repeat(40)).is_ok());
        for bad in ["erika muster", "jürgen", "a@b.de", "<x>"] {
            assert_eq!(
                Username::parse(bad),
                Err(UsernameError::Characters),
                "{bad}"
            );
        }
    }

    #[test]
    fn display_names_collapse_whitespace() {
        assert_eq!(
            DisplayName::parse("  Erika   M. ").unwrap().as_str(),
            "Erika M."
        );
        assert_eq!(DisplayName::parse(" "), Err(DisplayNameError::Empty));
        assert_eq!(
            DisplayName::parse(&"x".repeat(61)),
            Err(DisplayNameError::TooLong)
        );
    }

    #[test]
    fn new_passwords_need_length_and_may_not_be_obvious() {
        let erika = Username::parse("erikamusterfrau").unwrap();
        assert_eq!(
            check_new_password("kurz", &erika),
            Err(PasswordError::TooShort)
        );
        assert_eq!(
            check_new_password("ErikaMusterfrau", &erika),
            Err(PasswordError::IsUsername)
        );
        assert_eq!(
            check_new_password("Passwort1234", &erika),
            Err(PasswordError::Common)
        );
        assert_eq!(
            check_new_password(&"x".repeat(1025), &erika),
            Err(PasswordError::TooLong)
        );
        assert_eq!(
            check_new_password("pferd batterie heftklammer", &erika),
            Ok(())
        );
    }

    #[test]
    fn a_hashed_password_verifies_and_another_does_not() {
        let hash = hash_password("pferd batterie heftklammer").unwrap();
        assert!(
            hash.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{hash}"
        );
        assert!(verify_password("pferd batterie heftklammer", &hash));
        assert!(!verify_password("pferd batterie heftklammern", &hash));
        assert!(!verify_password("x", "kein hash"));
        assert!(!verify_password("x", dummy_hash()));
    }

    #[test]
    fn generated_passwords_are_long_and_readable() {
        let password = generate_password().unwrap();
        assert_eq!(password.len(), 29, "{password}");
        assert_ne!(password, generate_password().unwrap());
        assert!(
            password
                .chars()
                .all(|c| c == '-' || "abcdefghijkmnpqrstuvwxyz23456789".contains(c))
        );
        let anyone = Username::parse("erika").unwrap();
        assert_eq!(check_new_password(&password, &anyone), Ok(()));
    }

    #[test]
    fn tokens_are_random_and_stored_as_hashes() {
        let first = Token::generate().unwrap();
        let second = Token::generate().unwrap();
        assert_ne!(first.text, second.text);
        assert_eq!(first.text.len(), 43);
        assert_eq!(token_hash(&first.text), first.hash);
    }

    #[test]
    fn form_tokens_belong_to_their_session() {
        let session = Token::generate().unwrap().text;
        let other = Token::generate().unwrap().text;
        let token = csrf_token(&session);
        assert_eq!(token.len(), 43);
        assert!(
            token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        );
        assert!(csrf_matches(&session, &token));
        assert!(!csrf_matches(&other, &token));
        assert!(!csrf_matches(&session, ""));
        assert!(!csrf_matches(&session, &session));
    }

    #[test]
    fn the_setup_code_matches_however_it_is_typed() {
        let (text, code) = SetupCode::generate().unwrap();
        assert_eq!(text.len(), 39, "{text}");
        assert!(code.matches(&text));
        assert!(code.matches(&text.to_lowercase().replace('-', " ")));
        assert!(!code.matches(""));
        let other = SetupCode::from_text("0000-0000-0000-0000-0000-0000-0000-0000");
        assert!(!other.matches(&text));
    }
}

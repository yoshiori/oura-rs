use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest as _, Sha256};

use crate::{Error, Result};

/// Random bytes behind each `state` and PKCE verifier: 256 bits, which
/// base64url-encode to 43 characters (the RFC 7636 minimum verifier length).
const RANDOM_BYTES: usize = 32;
const VERIFIER_MIN_LEN: usize = 43;
const VERIFIER_MAX_LEN: usize = 128;

/// A PKCE code verifier (RFC 7636): the secret half of the challenge sent in
/// the authorization URL, needed again by [`App::exchange_code`](super::App::exchange_code).
///
/// `Debug` is redacted. If the two steps of a login run in different
/// processes, persist [`expose_secret`](Self::expose_secret) securely and
/// rebuild the verifier with [`new`](Self::new).
#[derive(Clone, PartialEq, Eq)]
pub struct PkceVerifier(String);

impl PkceVerifier {
    /// Wraps a verifier that was persisted between the two login steps.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidArgument`] unless it has 43 to 128
    /// characters from `A-Z a-z 0-9 - . _ ~` (RFC 7636, section 4.1).
    pub fn new(verifier: impl Into<String>) -> Result<Self> {
        let verifier = verifier.into();
        let valid_len = (VERIFIER_MIN_LEN..=VERIFIER_MAX_LEN).contains(&verifier.len());
        let valid_chars = verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~'));
        if !valid_len || !valid_chars {
            return Err(Error::invalid_argument(
                "the PKCE verifier must have 43 to 128 characters from A-Z a-z 0-9 - . _ ~; \
                 pass the value of AuthorizationRequest::pkce_verifier unchanged",
            ));
        }
        Ok(Self(verifier))
    }

    pub(crate) fn generate() -> Result<Self> {
        Ok(Self(random_token()?))
    }

    /// Returns the raw verifier.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }

    /// The `S256` challenge: BASE64URL(SHA256(verifier)) without padding.
    pub(crate) fn challenge(&self) -> String {
        URL_SAFE_NO_PAD.encode(Sha256::digest(self.0.as_bytes()))
    }
}

impl fmt::Debug for PkceVerifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PkceVerifier(REDACTED)")
    }
}

/// 256 random bits from the operating system, base64url-encoded.
pub(crate) fn random_token() -> Result<String> {
    let mut bytes = [0u8; RANDOM_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| {
        Error::invalid_config(format!(
            "the operating system's random number generator failed ({e}); OAuth state and \
             PKCE values cannot be generated safely on this system"
        ))
    })?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// Compares in time that depends only on the lengths, so that a forged
/// `state` cannot be guessed byte by byte from response timing.
pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let diff = a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y));
    std::hint::black_box(diff) == 0
}

/// The start of a login: the URL to send the user to, plus the values needed
/// to finish it.
///
/// Keep [`state`](Self::state) and [`pkce_verifier`](Self::pkce_verifier)
/// until the user comes back, then pass them to
/// [`parse_redirect`](super::parse_redirect) and
/// [`App::exchange_code`](super::App::exchange_code). `Debug` redacts the
/// verifier.
#[must_use = "send the user to url() and keep the request until the redirect arrives"]
#[derive(Clone)]
pub struct AuthorizationRequest {
    pub(crate) url: String,
    pub(crate) state: String,
    pub(crate) pkce_verifier: PkceVerifier,
}

impl AuthorizationRequest {
    /// The URL to open in the user's browser.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The random `state` sent in the URL; the redirect must carry it back.
    pub fn state(&self) -> &str {
        &self.state
    }

    /// The PKCE verifier to send with the authorization code.
    pub fn pkce_verifier(&self) -> &PkceVerifier {
        &self.pkce_verifier
    }
}

impl fmt::Debug for AuthorizationRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AuthorizationRequest")
            .field("url", &self.url)
            .field("state", &self.state)
            .field("pkce_verifier", &self.pkce_verifier)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_matches_rfc_7636_appendix_b() {
        let verifier = PkceVerifier::new("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk").unwrap();
        assert_eq!(
            verifier.challenge(),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn generated_verifiers_are_valid_and_unique() {
        let a = PkceVerifier::generate().unwrap();
        let b = PkceVerifier::generate().unwrap();
        assert_ne!(a, b);
        assert_eq!(a.expose_secret().len(), VERIFIER_MIN_LEN);
        assert!(PkceVerifier::new(a.expose_secret()).is_ok());
    }

    #[test]
    fn verifier_length_and_alphabet_are_checked() {
        assert!(PkceVerifier::new("a".repeat(42)).is_err());
        assert!(PkceVerifier::new("a".repeat(43)).is_ok());
        assert!(PkceVerifier::new("a".repeat(128)).is_ok());
        assert!(PkceVerifier::new("a".repeat(129)).is_err());
        assert!(PkceVerifier::new(format!("{}+", "a".repeat(42))).is_err());
        assert!(PkceVerifier::new(format!("{}~._-", "a".repeat(40))).is_ok());
    }

    #[test]
    fn verifier_errors_and_debug_do_not_contain_the_verifier() {
        let secret = format!("{}!", "s".repeat(50));
        let err = PkceVerifier::new(secret.clone()).unwrap_err();
        assert!(!err.to_string().contains(&secret));
        let ok = PkceVerifier::new("v".repeat(60)).unwrap();
        assert_eq!(format!("{ok:?}"), "PkceVerifier(REDACTED)");
    }

    #[test]
    fn constant_time_eq_compares_content_and_length() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(constant_time_eq(b"", b""));
    }
}

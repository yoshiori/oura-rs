use std::fmt;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::AccessToken;
use crate::auth::RefreshToken;

/// The tokens of one logged-in user: an access token, usually a refresh token,
/// and when the access token expires.
///
/// `Debug` is redacted.
///
/// # Serialization exposes the secrets
///
/// `TokenSet` implements `Serialize` / `Deserialize` so that a
/// [`TokenStore`](super::TokenStore) can persist it, and **the serialized form
/// contains the raw access and refresh tokens**. Write it only to storage that
/// only the user can read (as [`FileTokenStore`](super::FileTokenStore) does),
/// never to logs.
///
/// The JSON shape is stable: a flat object with `access_token` (string),
/// `refresh_token` (string or `null`) and `expires_at` (RFC 3339 UTC
/// timestamp ending in `Z`, with as many fractional-second digits as needed,
/// up to nine and none for whole seconds; or `null`). Missing optional fields read as `null`, and unknown
/// fields are ignored so that later versions can add fields.
///
/// ```json
/// {"access_token":"...","refresh_token":"...","expires_at":"2026-12-06T00:00:00Z"}
/// ```
#[derive(Clone, PartialEq, Eq)]
pub struct TokenSet {
    access_token: AccessToken,
    refresh_token: Option<RefreshToken>,
    expires_at: Option<Timestamp>,
}

impl TokenSet {
    /// Creates a token set, for example from tokens obtained elsewhere.
    pub fn new(
        access_token: AccessToken,
        refresh_token: Option<RefreshToken>,
        expires_at: Option<Timestamp>,
    ) -> Self {
        Self {
            access_token,
            refresh_token,
            expires_at,
        }
    }

    /// Builds a token set from a token response received at `now`, which
    /// said the access token lives for `expires_in` seconds.
    pub(crate) fn from_expires_in(
        access_token: AccessToken,
        refresh_token: Option<RefreshToken>,
        expires_in: Option<u64>,
        now: Timestamp,
    ) -> Self {
        let expires_at = expires_in.and_then(|secs| {
            let secs = i64::try_from(secs).ok()?;
            now.checked_add(SignedDuration::from_secs(secs)).ok()
        });
        Self::new(access_token, refresh_token, expires_at)
    }

    /// The access token.
    pub fn access_token(&self) -> &AccessToken {
        &self.access_token
    }

    /// The refresh token, if the server issued one.
    pub fn refresh_token(&self) -> Option<&RefreshToken> {
        self.refresh_token.as_ref()
    }

    /// When the access token expires, if known.
    pub fn expires_at(&self) -> Option<Timestamp> {
        self.expires_at
    }

    /// Whether the access token has expired at `now`, or will within `skew`.
    ///
    /// A token without a known expiry never counts as expired; the API
    /// answering HTTP 401 is then the only sign.
    pub fn is_expired_at(&self, now: Timestamp, skew: Duration) -> bool {
        let Some(expires_at) = self.expires_at else {
            return false;
        };
        let skew = SignedDuration::try_from(skew).unwrap_or(SignedDuration::MAX);
        match now.checked_add(skew) {
            Ok(deadline) => deadline >= expires_at,
            Err(_) => true,
        }
    }
}

impl fmt::Debug for TokenSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenSet")
            .field("access_token", &self.access_token)
            .field("refresh_token", &self.refresh_token)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// The stored JSON shape. Changing it breaks every token file already
/// written: only add optional fields.
#[derive(Serialize)]
struct StoredRef<'a> {
    access_token: &'a str,
    refresh_token: Option<&'a str>,
    expires_at: Option<Timestamp>,
}

#[derive(Deserialize)]
struct Stored {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_at: Option<Timestamp>,
}

impl Serialize for TokenSet {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        StoredRef {
            access_token: self.access_token.expose_secret(),
            refresh_token: self.refresh_token.as_ref().map(RefreshToken::expose_secret),
            expires_at: self.expires_at,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for TokenSet {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = Stored::deserialize(deserializer)?;
        Ok(Self::new(
            AccessToken::new(stored.access_token),
            stored.refresh_token.map(RefreshToken::new),
            stored.expires_at,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn full() -> TokenSet {
        TokenSet::new(
            AccessToken::new("access-secret"),
            Some(RefreshToken::new("refresh-secret")),
            Some(ts("2026-12-06T00:00:00Z")),
        )
    }

    #[test]
    fn expires_at_is_now_plus_expires_in() {
        let now = ts("2026-12-05T12:00:00Z");
        let set = TokenSet::from_expires_in(AccessToken::new("a"), None, Some(86_400), now);
        assert_eq!(set.expires_at(), Some(ts("2026-12-06T12:00:00Z")));
        let set = TokenSet::from_expires_in(AccessToken::new("a"), None, None, now);
        assert_eq!(set.expires_at(), None);
        let set = TokenSet::from_expires_in(AccessToken::new("a"), None, Some(u64::MAX), now);
        assert_eq!(set.expires_at(), None, "an absurd expires_in is ignored");
    }

    #[test]
    fn is_expired_at_honours_the_skew() {
        let set = full();
        let skew = Duration::from_secs(60);
        assert!(!set.is_expired_at(ts("2026-12-05T23:58:59Z"), skew));
        assert!(set.is_expired_at(ts("2026-12-05T23:59:00Z"), skew));
        assert!(set.is_expired_at(ts("2026-12-06T00:00:00Z"), Duration::ZERO));
        assert!(!set.is_expired_at(ts("2026-12-05T23:59:59Z"), Duration::ZERO));
        assert!(set.is_expired_at(ts("2027-01-01T00:00:00Z"), skew));
        assert!(set.is_expired_at(ts("2026-12-05T00:00:00Z"), Duration::MAX));
    }

    #[test]
    fn unknown_expiry_never_expires() {
        let set = TokenSet::new(AccessToken::new("a"), None, None);
        assert!(!set.is_expired_at(Timestamp::MAX, Duration::from_secs(60)));
    }

    #[test]
    fn debug_is_redacted() {
        let debug = format!("{:?}", full());
        assert!(!debug.contains("access-secret"), "{debug}");
        assert!(!debug.contains("refresh-secret"), "{debug}");
        assert!(debug.contains("2026-12-06T00:00:00Z"), "{debug}");
    }

    #[test]
    fn stored_json_shape_is_pinned() {
        assert_eq!(
            serde_json::to_string(&full()).unwrap(),
            r#"{"access_token":"access-secret","refresh_token":"refresh-secret","expires_at":"2026-12-06T00:00:00Z"}"#
        );
        let minimal = TokenSet::new(AccessToken::new("a"), None, None);
        assert_eq!(
            serde_json::to_string(&minimal).unwrap(),
            r#"{"access_token":"a","refresh_token":null,"expires_at":null}"#
        );
    }

    #[test]
    fn fractional_expiry_is_stored_with_its_fraction() {
        // `expires_at` is `Timestamp::now()` plus whole seconds, so stored
        // values carry the clock's fraction.
        let set = TokenSet::new(
            AccessToken::new("a"),
            None,
            Some(ts("2026-12-06T00:00:00.123456789Z")),
        );
        let json = serde_json::to_string(&set).unwrap();
        assert_eq!(
            json,
            r#"{"access_token":"a","refresh_token":null,"expires_at":"2026-12-06T00:00:00.123456789Z"}"#
        );
        assert_eq!(serde_json::from_str::<TokenSet>(&json).unwrap(), set);
        let millis = TokenSet::new(
            AccessToken::new("a"),
            None,
            Some(ts("2026-12-06T00:00:00.5Z")),
        );
        assert!(
            serde_json::to_string(&millis)
                .unwrap()
                .contains(r#""expires_at":"2026-12-06T00:00:00.5Z""#)
        );
    }

    #[test]
    fn json_round_trips_and_ignores_unknown_fields() {
        let json = serde_json::to_value(full()).unwrap();
        assert_eq!(serde_json::from_value::<TokenSet>(json).unwrap(), full());
        let mut extended = serde_json::to_value(full()).unwrap();
        extended["scope"] = json!("daily heartrate");
        extended["written_by"] = json!({"name": "a later version"});
        assert_eq!(
            serde_json::from_value::<TokenSet>(extended).unwrap(),
            full()
        );
        let minimal: TokenSet = serde_json::from_value(json!({"access_token": "a"})).unwrap();
        assert_eq!(minimal, TokenSet::new(AccessToken::new("a"), None, None));
    }

    #[test]
    fn json_without_access_token_is_rejected() {
        assert!(serde_json::from_value::<TokenSet>(json!({"refresh_token": "r"})).is_err());
    }
}

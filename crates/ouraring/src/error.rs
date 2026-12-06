use std::fmt;
use std::time::Duration;

use crate::DecodeReason;

/// A `Result` whose error is [`Error`].
pub type Result<T> = std::result::Result<T, Error>;

type BoxError = Box<dyn std::error::Error + Send + Sync>;

/// Everything that can go wrong when talking to the Oura API.
///
/// Every message states the cause and what to do about it. No error ever
/// contains an access token or a response body that could hold health data.
///
/// The `Display` texts are for people and are not part of the stable API:
/// they may change in any release. Branch on the variants and their fields
/// instead ([`ReauthReason`], [`OAuthErrorCode`], [`CredentialKind`],
/// [`status`](Self::status)).
///
/// # Errors of a request
///
/// Every method that sends a request to the Oura API can return
/// [`TokenSource`](Self::TokenSource) (no access token could be obtained,
/// [`Client`](crate::Client) only), one of the HTTP status errors
/// ([`BadRequest`](Self::BadRequest), [`Unauthorized`](Self::Unauthorized),
/// [`InsufficientScope`](Self::InsufficientScope) ([`Client`](crate::Client)
/// only), [`Forbidden`](Self::Forbidden), [`NotFound`](Self::NotFound),
/// [`Validation`](Self::Validation), [`RateLimited`](Self::RateLimited),
/// [`Api`](Self::Api)), [`Transport`](Self::Transport) (the request could
/// not be sent or the response not read) and [`Decode`](Self::Decode) (a
/// successful response does not match the expected type). The `# Errors`
/// section of each method names the errors it adds.
///
/// # Error chain
///
/// [`Transport`](Self::Transport), [`TokenSource`](Self::TokenSource) and
/// [`TokenStore`](Self::TokenStore) wrap another error. Their `Display`
/// names that error's own message, so the text is useful by itself, and
/// [`source`](std::error::Error::source) continues with *that error's*
/// source. Walking the chain (as `anyhow`'s `{:#}` does) therefore prints
/// every message exactly once. The wrapped error itself is in the variant's
/// `source` field; the concrete type behind `Transport`'s `source` is
/// unspecified. [`Decode`](Self::Decode) has no source: serde's message
/// quotes the response value that failed, so it is replaced by the path and
/// a [`DecodeReason`], and neither `Display`, `Debug` nor the chain can show
/// a value from the response.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// HTTP 401. From a [`Client`](crate::Client): the access token was
    /// rejected, and the [`TokenSource`](crate::TokenSource) did not supply a
    /// different one (or the retry with it was rejected too); a 401 that
    /// names a missing scope is [`InsufficientScope`](Self::InsufficientScope)
    /// instead. From
    /// [`webhook::Admin`](crate::webhook::Admin): the client ID or secret was
    /// missing or rejected. `credentials` says which.
    #[non_exhaustive]
    Unauthorized {
        /// The `detail` message from Oura.
        detail: String,
        /// Which credentials Oura rejected.
        credentials: CredentialKind,
    },

    /// HTTP 401 from a [`Client`](crate::Client) whose `detail` says the
    /// access token was not granted the scope this data needs, such as
    /// "Token is not authorized access stress scope." (Oura answers a missing
    /// scope with 401, not 403).
    ///
    /// The token itself is fine, so it is neither renewed nor retried: a
    /// renewed token carries the same scopes. The user has to log in again
    /// and grant the scope. Other endpoints still work with the same token.
    #[non_exhaustive]
    InsufficientScope {
        /// The scope named in `detail`, if it could be read from it (Oura's
        /// wording is not documented). It may be
        /// [`Scope::Unknown`](crate::oauth::Scope::Unknown) for a scope this
        /// version does not name.
        scope: Option<crate::oauth::Scope>,
        /// The `detail` message from Oura.
        detail: String,
    },

    /// HTTP 403. From a [`Client`](crate::Client): the token is valid but may
    /// not read this data. From [`webhook::Admin`](crate::webhook::Admin):
    /// Oura's spec documents 403 for a subscription ID that does not exist.
    /// `credentials` says which.
    #[non_exhaustive]
    Forbidden {
        /// The `detail` message from Oura.
        detail: String,
        /// Which credentials the request was sent with.
        credentials: CredentialKind,
    },

    /// HTTP 404: no such document or endpoint.
    #[non_exhaustive]
    NotFound {
        /// The `detail` message from Oura.
        detail: String,
    },

    /// HTTP 400: the request parameters were rejected.
    #[non_exhaustive]
    BadRequest {
        /// The `detail` message from Oura.
        detail: String,
    },

    /// HTTP 422: request validation failed.
    #[non_exhaustive]
    Validation {
        /// The individual problems Oura reported.
        errors: Vec<ValidationIssue>,
    },

    /// HTTP 429: a rate limit was hit and was not (or no longer) retried.
    #[non_exhaustive]
    RateLimited {
        /// How long Oura asked to wait (`Retry-After`).
        retry_after: Option<Duration>,
        /// The request ceiling for the window (`X-RateLimit-Limit`).
        limit: Option<u64>,
        /// The length of the rate-limit window (`X-RateLimit-Window`).
        window: Option<Duration>,
        /// When the window resets (`X-RateLimit-Reset`).
        reset: Option<jiff::Timestamp>,
        /// Which limit fired (`X-RateLimit-Tier`).
        tier: Option<String>,
    },

    /// Any other non-success HTTP status.
    #[non_exhaustive]
    Api {
        /// The HTTP status code.
        status: u16,
        /// The start of the response body (at most 1 KiB). Only non-success
        /// responses get here, and their bodies are error pages or messages,
        /// not the user's data.
        body: String,
    },

    /// The request could not be sent or the response could not be read.
    #[non_exhaustive]
    Transport {
        /// The underlying I/O or HTTP error. Its concrete type is unspecified.
        source: BoxError,
    },

    /// A successful response did not match the expected type.
    ///
    /// Neither field contains anything from the response: `path` is built
    /// from the model's field names and array indexes, and `reason` from a
    /// closed set. serde's own message, which quotes the value that failed,
    /// is not kept.
    #[non_exhaustive]
    Decode {
        /// Where in the JSON document decoding failed, such as
        /// `data[3].timestamp`. For a missing field it ends with the field's
        /// name; for invalid JSON it may be `.`.
        path: String,
        /// Why decoding failed there.
        reason: DecodeReason,
    },

    /// A successful response broke the API's protocol, such as a list that
    /// repeated the pagination token it was sent.
    #[non_exhaustive]
    InvalidResponse {
        /// What was wrong and what to do about it.
        message: String,
    },

    /// The client configuration is invalid.
    #[non_exhaustive]
    InvalidConfig {
        /// What is wrong and how to fix it.
        message: String,
    },

    /// An argument passed to a request method is invalid.
    #[non_exhaustive]
    InvalidArgument {
        /// What is wrong and how to fix it.
        message: String,
    },

    /// The [`TokenSource`](crate::TokenSource) failed to produce a token.
    #[non_exhaustive]
    TokenSource {
        /// The error raised by the token source.
        source: BoxError,
    },

    /// Oura's OAuth server refused a request (token exchange, refresh or
    /// revocation), or the authorization redirect carried an `error` (for
    /// example `access_denied` when the user declined).
    #[non_exhaustive]
    OAuth {
        /// The OAuth error code, such as `invalid_grant` or `access_denied`;
        /// [`OAuthErrorCode::as_str`] gives it as Oura sent it.
        error: OAuthErrorCode,
        /// The human-readable `error_description`, if one was given.
        description: Option<String>,
    },

    /// The stored login cannot be used any more: nothing is stored, there is
    /// no refresh token, or Oura rejected the refresh token.
    #[non_exhaustive]
    ReauthRequired {
        /// Why the stored tokens cannot be used.
        reason: ReauthReason,
        /// The same, for people, with details such as Oura's error code.
        message: String,
    },

    /// The `state` of an authorization redirect differs from the one the
    /// login was started with (see [`oauth::parse_redirect`](crate::oauth::parse_redirect)).
    #[non_exhaustive]
    StateMismatch {},

    /// A [`TokenStore`](crate::oauth::TokenStore) could not load or save tokens.
    #[non_exhaustive]
    TokenStore {
        /// The error raised by the store; it names the file and what to do.
        source: BoxError,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized {
                detail,
                credentials,
            } => f.write_str(&unauthorized_message(detail, *credentials)),
            Self::InsufficientScope {
                scope: Some(scope),
                detail,
            } => write!(
                f,
                "the Oura login was not granted the `{scope}` scope this data needs (HTTP 401: \
                 {detail}); run the OAuth login flow again, requesting `{scope}`, and have \
                 the user keep it selected on the consent page"
            ),
            Self::InsufficientScope {
                scope: None,
                detail,
            } => write!(
                f,
                "the Oura login was not granted a scope this data needs (HTTP 401: {detail}); \
                 run the OAuth login flow again, requesting the scope the message names, and \
                 have the user keep it selected on the consent page"
            ),
            Self::Forbidden {
                detail,
                credentials,
            } => f.write_str(&forbidden_message(detail, *credentials)),
            Self::NotFound { detail } => write!(
                f,
                "Oura found nothing at this address (HTTP 404: {detail}): check the document \
                 ID and the endpoint path"
            ),
            Self::BadRequest { detail } => write!(
                f,
                "Oura rejected the request parameters (HTTP 400: {detail}); fix the \
                 parameters, for example keep datetime ranges within 30 days"
            ),
            Self::Validation { errors } => write!(
                f,
                "Oura could not validate the request (HTTP 422: {}); fix the listed parameters",
                format_issues(errors)
            ),
            Self::RateLimited {
                retry_after, tier, ..
            } => write!(
                f,
                "Oura rate limit exceeded (HTTP 429{}); wait before retrying, or use webhooks \
                 to need fewer requests",
                format_rate_limit(*retry_after, tier.as_deref())
            ),
            Self::Api { status, body } => write!(
                f,
                "Oura answered with unexpected HTTP status {status}; retry later, and report \
                 it if it persists (response starts with: {body:?})"
            ),
            // `{source}` is the wrapped error's own message only; its causes
            // follow through `Error::source`.
            Self::Transport { source } => write!(
                f,
                "could not reach the Oura API ({source}); check the network connection and \
                 the base URL, then retry"
            ),
            Self::Decode { path, reason } => write!(
                f,
                "could not decode the Oura response at `{path}`: {reason}; the API may have \
                 changed: please report it, and use `Client::raw` meanwhile"
            ),
            Self::InvalidResponse { message } => {
                write!(f, "invalid response from Oura: {message}")
            }
            Self::InvalidConfig { message } => {
                write!(f, "invalid client configuration: {message}")
            }
            Self::InvalidArgument { message } => write!(f, "invalid argument: {message}"),
            Self::TokenSource { source } => write!(
                f,
                "the token source failed to provide an access token: {source}"
            ),
            Self::OAuth { error, description } => write!(
                f,
                "Oura's OAuth server refused the request ({error}{}); check the application's \
                 client ID, client secret and redirect URI, or run the login flow again",
                format_description(description.as_deref())
            ),
            Self::ReauthRequired { message, .. } => write!(
                f,
                "the Oura login has to be renewed ({message}); run the OAuth login flow again \
                 (authorize, then exchange the code) and store the new tokens"
            ),
            Self::StateMismatch {} => f.write_str(
                "the OAuth redirect's `state` does not match this login attempt: the redirect \
                 may be forged or belong to an older attempt; start the login flow again and \
                 use the redirect that follows it",
            ),
            Self::TokenStore { source } => write!(f, "the token store failed: {source}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            // Display already names the wrapped error; continue below it.
            Self::Transport { source }
            | Self::TokenSource { source }
            | Self::TokenStore { source } => source.source(),
            _ => None,
        }
    }
}

impl Error {
    /// Wraps a failure inside a user-supplied [`TokenSource`](crate::TokenSource).
    ///
    /// Use this from `TokenSource` implementations to report errors of your own.
    pub fn token_source(source: impl Into<BoxError>) -> Self {
        Self::TokenSource {
            source: source.into(),
        }
    }

    /// The HTTP status code, for errors that come from an HTTP response.
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::BadRequest { .. } => Some(400),
            Self::Unauthorized { .. } | Self::InsufficientScope { .. } => Some(401),
            Self::Forbidden { .. } => Some(403),
            Self::NotFound { .. } => Some(404),
            Self::Validation { .. } => Some(422),
            Self::RateLimited { .. } => Some(429),
            Self::Api { status, .. } => Some(*status),
            _ => None,
        }
    }

    /// How long Oura asked to wait, for [`Error::RateLimited`].
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::RateLimited { retry_after, .. } => *retry_after,
            _ => None,
        }
    }

    /// Whether this is a [`Error::Transport`] error caused by a timeout.
    pub fn is_timeout(&self) -> bool {
        match self {
            Self::Transport { source } => source
                .downcast_ref::<reqwest::Error>()
                .is_some_and(reqwest::Error::is_timeout),
            _ => false,
        }
    }

    /// Wraps a failure inside a [`TokenStore`](crate::oauth::TokenStore).
    ///
    /// Use this from `TokenStore` implementations; say in `source` what failed
    /// and how to fix it, and never include a token.
    pub fn token_store(source: impl Into<BoxError>) -> Self {
        Self::TokenStore {
            source: source.into(),
        }
    }

    pub(crate) fn reauth_required(reason: ReauthReason, message: impl Into<String>) -> Self {
        Self::ReauthRequired {
            reason,
            message: message.into(),
        }
    }

    pub(crate) fn transport(source: reqwest::Error) -> Self {
        // Drop the URL: it carries query parameters such as dates, which is
        // more than an error message needs.
        Self::Transport {
            source: Box::new(source.without_url()),
        }
    }

    pub(crate) fn invalid_config(message: impl Into<String>) -> Self {
        Self::InvalidConfig {
            message: message.into(),
        }
    }

    pub(crate) fn invalid_argument(message: impl Into<String>) -> Self {
        Self::InvalidArgument {
            message: message.into(),
        }
    }
}

/// Which credentials a request carried, for [`Error::Unauthorized`] and
/// [`Error::Forbidden`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CredentialKind {
    /// A user's OAuth access token, sent by a [`Client`](crate::Client).
    AccessToken,
    /// The application's client ID and secret, sent by
    /// [`webhook::Admin`](crate::webhook::Admin).
    ClientCredentials,
}

fn unauthorized_message(detail: &str, credentials: CredentialKind) -> String {
    match credentials {
        CredentialKind::AccessToken => format!(
            "Oura rejected the access token (HTTP 401: {detail}): it is expired, revoked or \
             invalid; obtain a new one (refresh it, or run the OAuth login flow again)"
        ),
        CredentialKind::ClientCredentials => format!(
            "Oura rejected the application's credentials (HTTP 401: {detail}): the client ID \
             or client secret is missing or wrong; copy both again from \
             https://cloud.ouraring.com/oauth/applications"
        ),
    }
}

fn forbidden_message(detail: &str, credentials: CredentialKind) -> String {
    match credentials {
        CredentialKind::AccessToken => format!(
            "Oura refused access (HTTP 403: {detail}): the token lacks the scope for this data, \
             or the user's Oura membership has expired; request the scope in the OAuth login \
             flow, or ask the user to renew their membership"
        ),
        CredentialKind::ClientCredentials => format!(
            "Oura refused the webhook request (HTTP 403: {detail}): no subscription has this ID \
             for this application; list the subscriptions to find the right ID"
        ),
    }
}

/// Why [`Error::ReauthRequired`] was returned: what a program can tell the
/// user, or decide, without reading the message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReauthReason {
    /// The [`TokenStore`](crate::oauth::TokenStore) holds no tokens: the
    /// user never logged in, or logged out.
    NoTokensStored,
    /// The access token has expired (or was rejected) and no refresh token
    /// is stored to renew it.
    NoRefreshToken,
    /// Oura rejected the stored refresh token (`invalid_grant`): it was
    /// revoked, has expired, or was already spent.
    RefreshTokenRejected,
}

crate::models::string_enum! {
    /// The `error` code of an OAuth error response (RFC 6749 sections 4.1.2.1
    /// and 5.2, RFC 6750, RFC 7009), as carried by [`Error::OAuth`].
    ///
    /// Oura was observed to send `invalid_client` (token endpoint, unknown
    /// client) and `invalid_token` (revoking a token that is already
    /// invalid); the other codes are the standard ones.
    pub enum OAuthErrorCode {
        /// The request is missing a parameter or is otherwise malformed.
        InvalidRequest = "invalid_request",
        /// Client authentication failed: unknown client ID or wrong secret.
        InvalidClient = "invalid_client",
        /// The authorization code or refresh token is invalid, expired,
        /// revoked or was issued to another client.
        InvalidGrant = "invalid_grant",
        /// The client may not use this grant type.
        UnauthorizedClient = "unauthorized_client",
        /// The grant type is not supported.
        UnsupportedGrantType = "unsupported_grant_type",
        /// The requested scope is invalid or exceeds what was granted.
        InvalidScope = "invalid_scope",
        /// The user (or the server) denied the authorization request.
        AccessDenied = "access_denied",
        /// The server does not support this `response_type`.
        UnsupportedResponseType = "unsupported_response_type",
        /// The authorization server hit an unexpected condition.
        ServerError = "server_error",
        /// The authorization server is temporarily unavailable.
        TemporarilyUnavailable = "temporarily_unavailable",
        /// The token is expired, revoked, malformed or otherwise invalid.
        InvalidToken = "invalid_token",
        /// The server cannot revoke this type of token.
        UnsupportedTokenType = "unsupported_token_type",
    }
}

/// One problem in an HTTP 422 validation response.
///
/// This is part of an [`Error`], not a response model, so its field names
/// are chosen for Rust rather than copied from the JSON: `kind` holds the
/// JSON's `type`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ValidationIssue {
    /// The kind of problem (the JSON's `type`), such as `missing` or
    /// `date_from_datetime_parsing`.
    pub kind: String,
    /// Where the problem is, such as `["query", "start_date"]`.
    pub loc: Vec<String>,
    /// A human-readable description.
    pub msg: String,
}

fn format_issues(errors: &[ValidationIssue]) -> String {
    if errors.is_empty() {
        return "no details given".to_owned();
    }
    errors
        .iter()
        .map(|issue| format!("{}: {}", issue.loc.join("."), issue.msg))
        .collect::<Vec<_>>()
        .join("; ")
}

fn format_description(description: Option<&str>) -> String {
    description.map_or_else(String::new, |d| format!(": {d}"))
}

fn format_rate_limit(retry_after: Option<Duration>, tier: Option<&str>) -> String {
    let mut out = String::new();
    if let Some(wait) = retry_after {
        out.push_str(&format!(", retry after {}s", wait.as_secs()));
    }
    if let Some(tier) = tier {
        out.push_str(&format!(", tier {tier}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detail() -> String {
        "some detail".to_owned()
    }

    #[test]
    fn messages_state_cause_and_remedy() {
        let cases: Vec<(Error, &[&str])> = vec![
            (
                Error::NotFound { detail: detail() },
                &["404", "document ID", "some detail"],
            ),
            (
                Error::BadRequest { detail: detail() },
                &["400", "fix the parameters", "some detail"],
            ),
            (
                Error::Validation {
                    errors: vec![ValidationIssue {
                        kind: "missing".into(),
                        loc: vec!["query".into(), "start_date".into()],
                        msg: "Field required".into(),
                    }],
                },
                &["422", "query.start_date: Field required"],
            ),
            (
                Error::RateLimited {
                    retry_after: Some(Duration::from_secs(30)),
                    limit: None,
                    window: None,
                    reset: None,
                    tier: Some("token".into()),
                },
                &["429", "retry after 30s", "tier token", "wait"],
            ),
            (
                Error::Api {
                    status: 503,
                    body: "unavailable".into(),
                },
                &["503", "retry later", "unavailable"],
            ),
            (
                Error::invalid_config("no token; call access_token()"),
                &["configuration", "access_token()"],
            ),
            (
                Error::token_source("disk on fire"),
                &["token source", "disk on fire"],
            ),
            (
                Error::OAuth {
                    error: "invalid_client".into(),
                    description: Some("Invalid client_id.".into()),
                },
                &[
                    "invalid_client: Invalid client_id.",
                    "client ID",
                    "login flow",
                ],
            ),
            (
                Error::OAuth {
                    error: "access_denied".into(),
                    description: None,
                },
                &["(access_denied)", "login flow"],
            ),
            (
                Error::reauth_required(ReauthReason::NoTokensStored, "no tokens are stored"),
                &["no tokens are stored", "login flow again"],
            ),
            (
                Error::StateMismatch {},
                &["state", "forged", "start the login flow again"],
            ),
            (
                Error::token_store("token file /x is corrupt; delete it"),
                &["token store", "/x", "delete it"],
            ),
        ];
        for (error, needles) in cases {
            let message = error.to_string();
            for needle in needles {
                assert!(message.contains(needle), "{message:?} lacks {needle:?}");
            }
        }
    }

    fn unauthorized(credentials: CredentialKind) -> String {
        Error::Unauthorized {
            detail: detail(),
            credentials,
        }
        .to_string()
    }

    fn forbidden(credentials: CredentialKind) -> String {
        Error::Forbidden {
            detail: detail(),
            credentials,
        }
        .to_string()
    }

    /// Each kind of caller gets only the advice that applies to it.
    #[test]
    fn credential_messages_match_the_credentials_sent() {
        let cases: [(String, &[&str], &[&str]); 4] = [
            (
                unauthorized(CredentialKind::AccessToken),
                &[
                    "401",
                    "some detail",
                    "access token",
                    "expired, revoked or invalid",
                    "OAuth login flow",
                ],
                &["client ID", "client secret", "subscription"],
            ),
            (
                unauthorized(CredentialKind::ClientCredentials),
                &[
                    "401",
                    "some detail",
                    "client ID or client secret",
                    "oauth/applications",
                ],
                &["access token", "OAuth login flow", "refresh"],
            ),
            (
                forbidden(CredentialKind::AccessToken),
                &["403", "some detail", "scope", "membership"],
                &["subscription", "client ID"],
            ),
            (
                forbidden(CredentialKind::ClientCredentials),
                &[
                    "403",
                    "some detail",
                    "no subscription has this ID",
                    "list the subscriptions",
                ],
                &["scope", "membership", "token"],
            ),
        ];
        for (message, present, absent) in cases {
            for needle in present {
                assert!(message.contains(needle), "{message:?} lacks {needle:?}");
            }
            for needle in absent {
                assert!(!message.contains(needle), "{message:?} has {needle:?}");
            }
        }
    }

    #[test]
    fn insufficient_scope_names_the_scope_and_the_remedy() {
        let named = Error::InsufficientScope {
            scope: Some(crate::oauth::Scope::Stress),
            detail: "Token is not authorized access stress scope.".into(),
        };
        let message = named.to_string();
        for needle in [
            "not granted the `stress` scope",
            "HTTP 401: Token is not authorized access stress scope.",
            "login flow again, requesting `stress`",
        ] {
            assert!(message.contains(needle), "{message:?} lacks {needle:?}");
        }
        for wrong in ["expired", "revoked", "refresh"] {
            assert!(!message.contains(wrong), "{message:?} has {wrong:?}");
        }
        assert_eq!(named.status(), Some(401));
        let unnamed = Error::InsufficientScope {
            scope: None,
            detail: "Token is not authorized to access this scope.".into(),
        };
        let message = unnamed.to_string();
        assert!(message.contains("not granted a scope"), "{message}");
        assert!(message.contains("login flow again"), "{message}");
        assert_eq!(unnamed.status(), Some(401));
    }

    #[test]
    fn status_and_retry_after() {
        assert_eq!(
            Error::Unauthorized {
                detail: detail(),
                credentials: CredentialKind::AccessToken
            }
            .status(),
            Some(401)
        );
        assert_eq!(
            Error::Forbidden {
                detail: detail(),
                credentials: CredentialKind::ClientCredentials
            }
            .status(),
            Some(403)
        );
        assert_eq!(Error::NotFound { detail: detail() }.status(), Some(404));
        assert_eq!(Error::BadRequest { detail: detail() }.status(), Some(400));
        assert_eq!(Error::Validation { errors: vec![] }.status(), Some(422));
        assert_eq!(
            Error::InvalidResponse {
                message: String::new()
            }
            .status(),
            None
        );
        assert_eq!(
            Error::Api {
                status: 502,
                body: String::new()
            }
            .status(),
            Some(502)
        );
        assert_eq!(Error::invalid_config("x").status(), None);
        let limited = Error::RateLimited {
            retry_after: Some(Duration::from_secs(5)),
            limit: None,
            window: None,
            reset: None,
            tier: None,
        };
        assert_eq!(limited.status(), Some(429));
        assert_eq!(limited.retry_after(), Some(Duration::from_secs(5)));
        assert_eq!(Error::NotFound { detail: detail() }.retry_after(), None);
    }

    /// An error with a message and an optional cause.
    #[derive(Debug)]
    struct Level {
        message: &'static str,
        cause: Option<Box<Level>>,
    }

    impl fmt::Display for Level {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.message)
        }
    }

    impl std::error::Error for Level {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            self.cause
                .as_deref()
                .map(|cause| cause as &(dyn std::error::Error + 'static))
        }
    }

    fn three_levels() -> Level {
        Level {
            message: "level-one",
            cause: Some(Box::new(Level {
                message: "level-two",
                cause: Some(Box::new(Level {
                    message: "level-three",
                    cause: None,
                })),
            })),
        }
    }

    /// What `anyhow`'s `{:#}` prints: every message of the chain, joined by
    /// `": "`.
    fn alternate_chain(error: &dyn std::error::Error) -> String {
        let mut out = error.to_string();
        let mut next = error.source();
        while let Some(cause) = next {
            out.push_str(": ");
            out.push_str(&cause.to_string());
            next = cause.source();
        }
        out
    }

    #[test]
    fn wrapped_errors_print_each_message_of_the_chain_once() {
        for error in [
            Error::Transport {
                source: Box::new(three_levels()),
            },
            Error::token_source(three_levels()),
            Error::token_store(three_levels()),
        ] {
            let top = error.to_string();
            assert!(top.contains("level-one"), "useful on its own: {top}");
            assert!(!top.contains("level-two"), "{top}");
            let chain = alternate_chain(&error);
            for message in ["level-one", "level-two", "level-three"] {
                assert_eq!(chain.matches(message).count(), 1, "{chain}");
            }
        }
    }

    #[test]
    fn decode_states_path_and_reason_and_has_no_source() {
        let error = crate::http::decode::<Vec<i64>>(br#"[1, "x"]"#).unwrap_err();
        let Error::Decode { path, reason } = &error else {
            panic!("{error:?}");
        };
        assert_eq!(path, "[1]");
        assert_eq!(
            *reason,
            DecodeReason::InvalidType {
                expected: crate::JsonKind::Integer,
                found: crate::JsonKind::String,
            }
        );
        let top = error.to_string();
        assert!(
            top.contains("at `[1]`: expected an integer, found a string;"),
            "{top}"
        );
        assert!(std::error::Error::source(&error).is_none());
    }

    #[test]
    fn error_is_send_sync_static() {
        fn assert_bounds<T: Send + Sync + 'static>() {}
        assert_bounds::<Error>();
    }
}

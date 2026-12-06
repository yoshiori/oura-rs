//! The request pipeline shared by every endpoint.

use std::str::FromStr;
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::HeaderMap;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::oauth::Scope;
use crate::{Client, CredentialKind, DecodeReason, Error, Result, ValidationIssue};

/// Error bodies are kept only up to this size: enough for any API message,
/// small enough not to bloat errors with a misbehaving proxy's HTML page.
const MAX_ERROR_BODY_BYTES: usize = 1024;

impl Client {
    /// Sends `GET {base_url}{path}?{query}` and decodes a successful JSON body.
    ///
    /// Steps: get a token, send it as a bearer token; on 401 ask the token
    /// source to renew once and retry; on 429 sleep for `Retry-After` and
    /// retry as the retry policy allows; map other failures to [`Error`];
    /// decode.
    pub(crate) async fn get_json<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(String, String)],
    ) -> Result<T> {
        let response = self.send(path, query).await?;
        decode_response(response).await
    }

    async fn send(&self, path: &str, query: &[(String, String)]) -> Result<reqwest::Response> {
        let inner = &self.inner;
        let url = format!("{}{}", inner.base_url, path);
        let mut token = inner.tokens.access_token().await?;
        let mut renewed = false;
        let mut rate_limit_retries = 0;
        loop {
            let response = inner
                .http
                .get(&url)
                .query(query)
                .bearer_auth(token.expose_secret())
                .send()
                .await
                .map_err(Error::transport)?;
            let status = response.status();
            if status.is_success() {
                return Ok(response);
            }
            if status == StatusCode::UNAUTHORIZED && !renewed {
                let body = response.bytes().await.map_err(Error::transport)?;
                let error = error_from_body(401, &body, CredentialKind::AccessToken);
                // A renewed token carries the same scopes, so renewing would
                // only spend a single-use refresh token.
                if matches!(error, Error::InsufficientScope { .. }) {
                    return Err(error);
                }
                renewed = true;
                match inner.tokens.renew(&token).await? {
                    Some(new_token) if new_token != token => {
                        token = new_token;
                        continue;
                    }
                    _ => return Err(error),
                }
            }
            if status == StatusCode::TOO_MANY_REQUESTS {
                let error = rate_limited(response.headers());
                let wait = inner
                    .retry
                    .wait_before_retry(rate_limit_retries, error.retry_after());
                if let Some(wait) = wait {
                    rate_limit_retries += 1;
                    tokio::time::sleep(wait).await;
                    continue;
                }
                return Err(error);
            }
            return Err(error_from_response(response, CredentialKind::AccessToken).await);
        }
    }
}

/// Reads a successful response's body and decodes it as JSON.
pub(crate) async fn decode_response<T: DeserializeOwned>(response: reqwest::Response) -> Result<T> {
    let body = response.bytes().await.map_err(Error::transport)?;
    decode(&body)
}

/// Decodes JSON, reporting where in the document it failed but never the
/// document itself (it is health data).
pub(crate) fn decode<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    let mut deserializer = serde_json::Deserializer::from_slice(body);
    let value = serde_path_to_error::deserialize(&mut deserializer)
        .map_err(|e| decode_error(e.path().to_string(), e.inner()))?;
    deserializer
        .end()
        .map_err(|e| decode_error(".".to_owned(), &e))?;
    Ok(value)
}

/// Builds [`Error::Decode`] without keeping serde's message, which quotes
/// the value that failed (see [`DecodeReason`]).
fn decode_error(path: String, error: &serde_json::Error) -> Error {
    let (reason, missing_field) = DecodeReason::classify(error);
    let path = match missing_field {
        Some(field) if path == "." => field,
        Some(field) => format!("{path}.{field}"),
        None => path,
    };
    Error::Decode { path, reason }
}

fn header<T: FromStr>(headers: &HeaderMap, name: &str) -> Option<T> {
    headers.get(name)?.to_str().ok()?.trim().parse().ok()
}

fn rate_limited(headers: &HeaderMap) -> Error {
    Error::RateLimited {
        retry_after: header(headers, "retry-after").map(Duration::from_secs),
        limit: header(headers, "x-ratelimit-limit"),
        window: header(headers, "x-ratelimit-window").map(Duration::from_secs),
        reset: header(headers, "x-ratelimit-reset")
            .and_then(|secs: i64| jiff::Timestamp::from_second(secs).ok()),
        tier: header(headers, "x-ratelimit-tier"),
    }
}

/// Maps a non-success response to an [`Error`]: 429 with its rate-limit
/// headers, 400/401/403/404 with Oura's `detail`, 422 with its issues, and
/// anything else as [`Error::Api`].
pub(crate) async fn error_from_response(
    response: reqwest::Response,
    credentials: CredentialKind,
) -> Error {
    let status = response.status();
    if status == StatusCode::TOO_MANY_REQUESTS {
        return rate_limited(response.headers());
    }
    match response.bytes().await {
        Ok(body) => error_from_body(status.as_u16(), &body, credentials),
        Err(e) => Error::transport(e),
    }
}

#[derive(Deserialize)]
struct DetailBody {
    detail: String,
}

#[derive(Deserialize)]
struct ValidationBody {
    detail: Vec<RawValidationIssue>,
}

#[derive(Deserialize)]
struct RawValidationIssue {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    loc: Vec<serde_json::Value>,
    #[serde(default)]
    msg: String,
}

fn error_from_body(status: u16, body: &[u8], credentials: CredentialKind) -> Error {
    if status == 422 {
        return match serde_json::from_slice::<ValidationBody>(body) {
            Ok(parsed) => Error::Validation {
                errors: parsed.detail.into_iter().map(validation_issue).collect(),
            },
            Err(_) => Error::Api {
                status,
                body: truncated(body),
            },
        };
    }
    let detail = || match serde_json::from_slice::<DetailBody>(body) {
        Ok(parsed) => parsed.detail,
        Err(_) if body.is_empty() => "no details given".to_owned(),
        Err(_) => truncated(body),
    };
    match status {
        400 => Error::BadRequest { detail: detail() },
        401 => {
            let detail = detail();
            match (credentials, missing_scope(&detail)) {
                (CredentialKind::AccessToken, Some(scope)) => {
                    Error::InsufficientScope { scope, detail }
                }
                _ => Error::Unauthorized {
                    detail,
                    credentials,
                },
            }
        }
        403 => Error::Forbidden {
            detail: detail(),
            credentials,
        },
        404 => Error::NotFound { detail: detail() },
        _ => Error::Api {
            status,
            body: truncated(body),
        },
    }
}

/// How Oura starts the `detail` of a 401 for a token without the scope the
/// data needs: "Token is not authorized access stress scope." (sic, observed
/// 2026-12-06).
const MISSING_SCOPE_PREFIX: &str = "token is not authorized";
/// Words that can stand before "scope" without being its name.
const NOT_A_SCOPE_NAME: &[&str] = &[
    "a",
    "access",
    "an",
    "authorized",
    "necessary",
    "required",
    "that",
    "the",
    "this",
    "to",
];
const MAX_SCOPE_NAME_CHARS: usize = 64;

/// Reads a missing-scope 401's `detail`: `None` if it is not one,
/// `Some(None)` if it is but the scope's name cannot be read from it.
///
/// Matched loosely, since the message is not documented and has a grammar
/// slip that may be fixed: the prefix, ignoring case, and a "scope" word;
/// the name is the word before the last "scope".
///
/// Both are required. Scope errors are never renewed, and what Oura says for
/// an expired or revoked token is not known: if it began with the same
/// words, treating it as a scope error would stop the token from ever being
/// refreshed. A missed scope error only costs one needless refresh.
fn missing_scope(detail: &str) -> Option<Option<Scope>> {
    let detail = detail.trim();
    let prefix = detail.get(..MISSING_SCOPE_PREFIX.len())?;
    if !prefix.eq_ignore_ascii_case(MISSING_SCOPE_PREFIX) {
        return None;
    }
    let words: Vec<&str> = detail.split_whitespace().collect();
    let is_scope_word = |word: &&str| {
        word.trim_end_matches(|c: char| c.is_ascii_punctuation())
            .eq_ignore_ascii_case("scope")
    };
    let scope_word = words.iter().rposition(is_scope_word)?;
    let name = scope_word
        .checked_sub(1)
        .map(|at| words[at].trim_matches(|c: char| matches!(c, '"' | '\'' | '`')))
        .filter(|name| {
            (1..=MAX_SCOPE_NAME_CHARS).contains(&name.len())
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
                && !NOT_A_SCOPE_NAME
                    .iter()
                    .any(|word| name.eq_ignore_ascii_case(word))
        });
    Some(name.map(Scope::from))
}

fn validation_issue(raw: RawValidationIssue) -> ValidationIssue {
    ValidationIssue {
        kind: raw.kind,
        loc: raw
            .loc
            .into_iter()
            .map(|part| match part {
                serde_json::Value::String(s) => s,
                other => other.to_string(),
            })
            .collect(),
        msg: raw.msg,
    }
}

pub(crate) fn truncated(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    if text.len() <= MAX_ERROR_BODY_BYTES {
        return text.into_owned();
    }
    let mut end = MAX_ERROR_BODY_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from_body(status: u16, body: &[u8]) -> Error {
        error_from_body(status, body, CredentialKind::AccessToken)
    }

    #[test]
    fn detail_bodies_map_to_variants() {
        let body = br#"{"detail":"nope"}"#;
        assert!(matches!(from_body(400, body), Error::BadRequest { detail } if detail == "nope"));
        assert!(
            matches!(from_body(401, body), Error::Unauthorized { detail, .. } if detail == "nope")
        );
        assert!(
            matches!(from_body(403, body), Error::Forbidden { detail, .. } if detail == "nope")
        );
        assert!(matches!(from_body(404, body), Error::NotFound { detail } if detail == "nope"));
        assert!(matches!(
            from_body(500, body),
            Error::Api { status: 500, .. }
        ));
    }

    #[test]
    fn missing_scope_details_are_read_loosely() {
        let cases = [
            (
                "Token is not authorized access stress scope.",
                Some(Some("stress")),
            ),
            (
                "Token is not authorized access ring_configuration scope.",
                Some(Some("ring_configuration")),
            ),
            // The grammar fixed, other case, quotes, trailing space.
            (
                "token is NOT authorized to access the 'heartrate' Scope. ",
                Some(Some("heartrate")),
            ),
            (
                "Token is not authorized access new_thing scope",
                Some(Some("new_thing")),
            ),
            // A scope error whose name cannot be read.
            ("Token is not authorized to access this scope.", Some(None)),
            ("Token is not authorized access st ress! scope", Some(None)),
            ("Token is not authorized scope", Some(None)),
            // Not a scope error: without a "scope" word it may be an expired
            // or revoked token, which must still be renewed.
            ("Token is not authorized.", None),
            ("Token is not authorized: expired", None),
            ("Token is not authorized access stress scopes", None),
            ("Token expired", None),
            ("Invalid token: not authorized access stress scope", None),
            ("", None),
            ("Tok", None),
        ];
        for (detail, expected) in cases {
            let found = missing_scope(detail);
            let found = found.as_ref().map(|s| s.as_ref().map(Scope::as_str));
            assert_eq!(found, expected, "{detail:?}");
        }
        assert_eq!(
            missing_scope("Token is not authorized access stress scope."),
            Some(Some(Scope::Stress))
        );
    }

    #[test]
    fn a_missing_scope_401_is_insufficient_scope_for_access_tokens_only() {
        let body = br#"{"detail":"Token is not authorized access stress scope."}"#;
        assert!(matches!(
            from_body(401, body),
            Error::InsufficientScope { scope: Some(Scope::Stress), detail }
                if detail == "Token is not authorized access stress scope."
        ));
        assert!(matches!(
            error_from_body(401, body, CredentialKind::ClientCredentials),
            Error::Unauthorized { .. }
        ));
        assert!(matches!(from_body(403, body), Error::Forbidden { .. }));
    }

    #[test]
    fn credential_errors_carry_the_callers_credentials() {
        for credentials in [
            CredentialKind::AccessToken,
            CredentialKind::ClientCredentials,
        ] {
            assert!(matches!(
                error_from_body(401, b"", credentials),
                Error::Unauthorized { credentials: c, .. } if c == credentials
            ));
            assert!(matches!(
                error_from_body(403, b"", credentials),
                Error::Forbidden { credentials: c, .. } if c == credentials
            ));
        }
    }

    #[test]
    fn non_json_detail_falls_back_to_body_text() {
        assert!(matches!(
            from_body(404, b"Not Found"),
            Error::NotFound { detail } if detail == "Not Found"
        ));
        assert!(matches!(
            from_body(404, b""),
            Error::NotFound { detail } if detail == "no details given"
        ));
    }

    #[test]
    fn validation_body_is_parsed() {
        let body = br#"{"detail":[{"type":"missing","loc":["query",0,"start_date"],"msg":"Field required","input":null,"ctx":{}}]}"#;
        let Error::Validation { errors } = from_body(422, body) else {
            panic!("not a validation error");
        };
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].kind, "missing");
        assert_eq!(errors[0].loc, ["query", "0", "start_date"]);
        assert_eq!(errors[0].msg, "Field required");
    }

    #[test]
    fn long_bodies_are_truncated_on_a_char_boundary() {
        let body = "é".repeat(MAX_ERROR_BODY_BYTES);
        let Error::Api { body, .. } = from_body(502, body.as_bytes()) else {
            panic!("not an api error");
        };
        assert!(body.len() <= MAX_ERROR_BODY_BYTES + '…'.len_utf8());
        assert!(body.ends_with('…'));
    }

    #[test]
    fn rate_limit_headers_are_parsed() {
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", "7".parse().unwrap());
        headers.insert("x-ratelimit-limit", "5000".parse().unwrap());
        headers.insert("x-ratelimit-window", "300".parse().unwrap());
        headers.insert("x-ratelimit-reset", "1798761600".parse().unwrap());
        headers.insert("x-ratelimit-tier", "token".parse().unwrap());
        let Error::RateLimited {
            retry_after,
            limit,
            window,
            reset,
            tier,
        } = rate_limited(&headers)
        else {
            panic!("not rate limited");
        };
        assert_eq!(retry_after, Some(Duration::from_secs(7)));
        assert_eq!(limit, Some(5000));
        assert_eq!(window, Some(Duration::from_secs(300)));
        assert_eq!(
            reset,
            Some(jiff::Timestamp::from_second(1_798_761_600).unwrap())
        );
        assert_eq!(tier.as_deref(), Some("token"));
    }

    #[test]
    fn unparseable_retry_after_is_none() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "retry-after",
            "Wed, 21 Oct 2026 07:28:00 GMT".parse().unwrap(),
        );
        assert_eq!(rate_limited(&headers).retry_after(), None);
    }
}

use std::collections::HashMap;

use super::pkce::constant_time_eq;
use crate::{Error, OAuthErrorCode, Result};

/// Only parses the query of a bare `code=..&state=..` string.
const PLACEHOLDER_BASE: &str = "http://localhost/";

/// Extracts the authorization `code` from the redirect that ends a login.
///
/// `redirect` may be the full redirect URL, its query (`?code=..&state=..`)
/// or the query without `?`. Values are percent-decoded. This function is
/// pure: it sends nothing.
///
/// # Errors
///
/// Checked in this order:
///
/// 1. Input that cannot be parsed, a repeated parameter, or an empty
///    `expected_state` is [`Error::InvalidArgument`].
/// 2. A `state` that differs from `expected_state` (compared in constant
///    time), or no `state` at all, is [`Error::StateMismatch`]: the redirect
///    may be forged, and its code must not be used. This applies to error
///    redirects too (RFC 6749 §10.12), so a forged `?error=access_denied`
///    is a state mismatch, not the user declining.
/// 3. An `error` parameter (for example `access_denied` when the user
///    declined) becomes [`Error::OAuth`] with the `error_description`, if
///    any.
/// 4. A missing or empty `code` is [`Error::InvalidArgument`].
pub fn parse_redirect(redirect: &str, expected_state: &str) -> Result<String> {
    if expected_state.is_empty() {
        return Err(Error::invalid_argument(
            "the expected OAuth state is empty; pass AuthorizationRequest::state of this login",
        ));
    }
    let params = query_params(redirect.trim())?;
    // The state comes first, error redirects included (RFC 6749 §10.12):
    // otherwise anyone could end a login with a forged `?error=...`.
    let state_matches = params
        .get("state")
        .is_some_and(|state| constant_time_eq(state.as_bytes(), expected_state.as_bytes()));
    if !state_matches {
        return Err(Error::StateMismatch {});
    }
    if let Some(error) = params.get("error") {
        return Err(Error::OAuth {
            error: OAuthErrorCode::from(error.as_str()),
            description: params.get("error_description").cloned(),
        });
    }
    match params.get("code") {
        Some(code) if !code.is_empty() => Ok(code.clone()),
        _ => Err(Error::invalid_argument(
            "the redirect has no `code` parameter; paste the whole URL the browser was sent \
             to after approving access",
        )),
    }
}

fn query_params(redirect: &str) -> Result<HashMap<String, String>> {
    let url = if redirect.contains("://") {
        reqwest::Url::parse(redirect)
    } else {
        let query = redirect.strip_prefix('?').unwrap_or(redirect);
        reqwest::Url::parse(&format!("{PLACEHOLDER_BASE}?{query}"))
    }
    .map_err(|_| {
        Error::invalid_argument(
            "the redirect is neither a URL nor a query string; paste the whole URL the browser \
             was sent to after approving access",
        )
    })?;
    let mut params = HashMap::new();
    for (key, value) in url.query_pairs() {
        if params
            .insert(key.clone().into_owned(), value.into_owned())
            .is_some()
        {
            return Err(Error::invalid_argument(format!(
                "the redirect repeats the `{key}` parameter; paste the URL exactly as the browser \
                 shows it"
            )));
        }
    }
    Ok(params)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE: &str = "expected-state";

    #[test]
    fn accepts_full_url_query_and_bare_query() {
        for input in [
            "http://localhost:8080/callback?code=abc&state=expected-state",
            "https://example.com/cb?state=expected-state&code=abc#fragment",
            "?code=abc&state=expected-state",
            "code=abc&state=expected-state",
            "  code=abc&state=expected-state\n",
        ] {
            assert_eq!(parse_redirect(input, STATE).unwrap(), "abc", "{input}");
        }
    }

    /// Oura's real redirect also carries `iss` (RFC 9207), which is ignored
    /// (observed 2026-12-06).
    #[test]
    fn the_issuer_parameter_oura_adds_is_ignored() {
        let code = parse_redirect(
            "http://localhost:8765/callback?code=abc&state=expected-state\
             &iss=https%3A%2F%2Fmoi.ouraring.com%2Foauth%2Fv2%2Fext%2Foauth-anonymous",
            STATE,
        )
        .unwrap();
        assert_eq!(code, "abc");
    }

    #[test]
    fn values_are_percent_decoded() {
        let code = parse_redirect("code=a%2Fb%2Bc+d&state=expected%2Dstate", STATE).unwrap();
        assert_eq!(code, "a/b+c d");
    }

    #[test]
    fn missing_or_empty_code_is_an_invalid_argument() {
        for input in ["state=expected-state", "code=&state=expected-state"] {
            let err = parse_redirect(input, STATE).unwrap_err();
            assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
            assert!(err.to_string().contains("code"), "{err}");
        }
    }

    #[test]
    fn wrong_or_missing_state_is_a_state_mismatch() {
        for input in [
            "code=abc&state=other",
            "code=abc&state=expected-stat",
            "code=abc&state=",
            "code=abc",
        ] {
            let err = parse_redirect(input, STATE).unwrap_err();
            assert!(
                matches!(err, Error::StateMismatch { .. }),
                "{input}: {err:?}"
            );
        }
    }

    #[test]
    fn error_redirect_becomes_an_oauth_error() {
        let err = parse_redirect(
            "http://localhost/cb?error=access_denied&error_description=User+denied+access&state=expected-state",
            STATE,
        )
        .unwrap_err();
        assert!(
            matches!(&err, Error::OAuth { error: OAuthErrorCode::AccessDenied, description }
                if description.as_deref() == Some("User denied access")),
            "{err:?}"
        );
        let err = parse_redirect("error=server_error&state=expected-state", STATE).unwrap_err();
        assert!(
            matches!(
                &err,
                Error::OAuth {
                    error: OAuthErrorCode::ServerError,
                    description: None
                }
            ),
            "{err:?}"
        );
    }

    /// RFC 6749 §10.12: `state` protects error redirects too, so a forged
    /// `?error=access_denied` must not be reported as the user declining.
    #[test]
    fn an_error_redirect_with_a_wrong_or_missing_state_is_a_state_mismatch() {
        for input in [
            "error=access_denied",
            "error=access_denied&error_description=User+denied+access",
            "error=access_denied&state=other",
            "error=server_error&state=",
            "http://localhost/cb?error=access_denied&state=expected-stat",
        ] {
            let err = parse_redirect(input, STATE).unwrap_err();
            assert!(
                matches!(err, Error::StateMismatch { .. }),
                "{input}: {err:?}"
            );
        }
    }

    #[test]
    fn repeated_parameters_are_rejected() {
        let err = parse_redirect("code=a&code=b&state=expected-state", STATE).unwrap_err();
        assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
    }

    #[test]
    fn unparseable_input_and_empty_expected_state_are_rejected() {
        let err = parse_redirect("http://[::1", STATE).unwrap_err();
        assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
        let err = parse_redirect("code=abc&state=", "").unwrap_err();
        assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
    }

    #[test]
    fn errors_do_not_echo_the_code() {
        let err = parse_redirect("code=secret-code-123&state=wrong", STATE).unwrap_err();
        assert!(!err.to_string().contains("secret-code-123"));
        assert!(!format!("{err:?}").contains("secret-code-123"));
    }
}

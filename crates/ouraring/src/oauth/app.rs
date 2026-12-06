use std::fmt;
use std::sync::OnceLock;
use std::time::Duration;

use jiff::Timestamp;
use serde::Deserialize;

use super::pkce::{PkceVerifier, random_token};
use super::{AuthorizationRequest, Scope, TokenSet};
use crate::auth::{ClientSecret, RefreshToken};
use crate::client::{DEFAULT_TIMEOUT, DEFAULT_USER_AGENT, parse_http_url, validate_user_agent};
use crate::http::{decode, truncated};
use crate::{AccessToken, Error, OAuthErrorCode, Result};

const AUTHORIZE_URL: &str = "https://cloud.ouraring.com/oauth/authorize";
const TOKEN_URL: &str = "https://api.ouraring.com/oauth/token";
const REVOKE_URL: &str = "https://api.ouraring.com/oauth/revoke";

/// An OAuth application registered at
/// <https://cloud.ouraring.com/oauth/applications>: its credentials and
/// redirect URI.
///
/// `App` runs the steps of Oura's authorization-code flow with PKCE:
/// [`authorize`](Self::authorize) builds the URL to send the user to,
/// [`exchange_code`](Self::exchange_code) turns the code from the redirect
/// into tokens, [`refresh`](Self::refresh) renews them and
/// [`revoke`](Self::revoke) ends the grant.
///
/// Configuration errors surface where they can be detected:
/// [`with_endpoints`](Self::with_endpoints) rejects an invalid URL itself,
/// while an empty client ID or redirect URI and an invalid user agent are
/// reported by each of those methods as [`Error::InvalidConfig`], before any
/// request is sent.
///
/// `Debug` redacts the client secret. Cloning is cheap enough to do per login.
///
/// # Token request errors
///
/// [`exchange_code`](Self::exchange_code), [`refresh`](Self::refresh) and
/// [`revoke`](Self::revoke) return [`Error::InvalidConfig`] for the
/// configuration problems above (or if the HTTP client cannot be
/// initialized), [`Error::OAuth`] when Oura answers with an OAuth error,
/// [`Error::Api`] for another non-success status, [`Error::Transport`] if the
/// request could not be sent, and (except `revoke`) [`Error::Decode`] if the
/// token response does not match the expected shape.
///
/// # Panics
///
/// Polling the future of a request (`exchange_code`, `refresh`, `revoke`)
/// outside a Tokio 1.x runtime panics.
#[derive(Clone)]
pub struct App {
    client_id: String,
    client_secret: ClientSecret,
    redirect_uri: String,
    user_agent: String,
    timeout: Duration,
    authorize_url: String,
    token_url: String,
    revoke_url: String,
    http: OnceLock<reqwest::Client>,
}

impl App {
    /// Describes a registered application. `redirect_uri` must be one of the
    /// redirect URIs registered for it, character for character.
    ///
    /// The secret is a [`ClientSecret`], not a string, so that it cannot be
    /// swapped with the client ID or the redirect URI by accident (both end
    /// up in the authorization URL the browser opens):
    ///
    /// ```
    /// use ouraring::ClientSecret;
    /// use ouraring::oauth::App;
    ///
    /// let app = App::new(
    ///     "my-client-id",
    ///     ClientSecret::new("my-client-secret"),
    ///     "http://localhost:8080/callback",
    /// );
    /// # let _ = app;
    /// ```
    ///
    /// ```compile_fail
    /// let app = ouraring::oauth::App::new(
    ///     "my-client-id",
    ///     "my-client-secret",
    ///     "http://localhost:8080/callback",
    /// );
    /// ```
    pub fn new(
        client_id: impl Into<String>,
        client_secret: ClientSecret,
        redirect_uri: impl Into<String>,
    ) -> Self {
        Self {
            client_id: client_id.into(),
            client_secret,
            redirect_uri: redirect_uri.into(),
            user_agent: DEFAULT_USER_AGENT.to_owned(),
            timeout: DEFAULT_TIMEOUT,
            authorize_url: AUTHORIZE_URL.to_owned(),
            token_url: TOKEN_URL.to_owned(),
            revoke_url: REVOKE_URL.to_owned(),
            http: OnceLock::new(),
        }
    }

    /// Overrides the `User-Agent` of token requests (default
    /// `ouraring/<version>`).
    #[must_use = "with_* returns the changed value and leaves the original unchanged"]
    pub fn with_user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self.http = OnceLock::new();
        self
    }

    /// Sets the total timeout of each token request (default 30 seconds).
    #[must_use = "with_* returns the changed value and leaves the original unchanged"]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self.http = OnceLock::new();
        self
    }

    /// Overrides Oura's OAuth endpoints, for tests or proxies. Each must be an
    /// `http` or `https` URL without credentials, query or fragment.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidConfig`] naming the first URL that is not such a URL.
    pub fn with_endpoints(
        mut self,
        authorize_url: &str,
        token_url: &str,
        revoke_url: &str,
    ) -> Result<Self> {
        for (name, url, example) in [
            ("authorize", authorize_url, AUTHORIZE_URL),
            ("token", token_url, TOKEN_URL),
            ("revoke", revoke_url, REVOKE_URL),
        ] {
            parse_http_url(url).map_err(|why| {
                Error::invalid_config(format!(
                    "the {name} URL {url:?} {why}; pass an http(s) URL such as {example}"
                ))
            })?;
        }
        self.authorize_url = authorize_url.to_owned();
        self.token_url = token_url.to_owned();
        self.revoke_url = revoke_url.to_owned();
        Ok(self)
    }

    /// The application's client ID.
    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    /// The redirect URI sent in every request.
    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    /// Starts a login: builds the URL to send the user to, with a fresh random
    /// `state` and a PKCE `S256` challenge.
    ///
    /// `scopes` must not be empty (pass [`Scope::ALL`] for everything). Keep
    /// the returned request until the user comes back to the redirect URI.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidConfig`] for an empty client ID or redirect URI, an
    /// invalid user agent, or if the system's random number generator fails;
    /// [`Error::InvalidArgument`] if `scopes` is empty or holds a scope whose
    /// name is empty or contains whitespace (an unknown name is sent as it
    /// is). Nothing is sent.
    pub fn authorize(&self, scopes: &[Scope]) -> Result<AuthorizationRequest> {
        self.check_config()?;
        let scope = scope_param(scopes)?;
        let state = random_token()?;
        let pkce_verifier = PkceVerifier::generate()?;
        // The URL is the default or was validated by `with_endpoints`.
        let mut url = reqwest::Url::parse(&self.authorize_url).map_err(|e| {
            Error::invalid_config(format!(
                "the authorize URL could not be parsed ({e}); pass a valid one to with_endpoints"
            ))
        })?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", &self.redirect_uri)
            .append_pair("scope", &scope)
            .append_pair("state", &state)
            .append_pair("code_challenge", &pkce_verifier.challenge())
            .append_pair("code_challenge_method", "S256");
        // Form encoding writes spaces as `+`; `%20` means a space to every
        // decoder, and a literal `+` has already become `%2B`.
        let url = url.as_str().replace('+', "%20");
        Ok(AuthorizationRequest {
            url,
            state,
            pkce_verifier,
        })
    }

    /// Exchanges the `code` from the redirect (see
    /// [`parse_redirect`](super::parse_redirect)) for tokens.
    ///
    /// Save the result in a [`TokenStore`](super::TokenStore) right away: it
    /// holds the only refresh token.
    ///
    /// # Errors
    ///
    /// See [token request errors](Self#token-request-errors).
    pub async fn exchange_code(
        &self,
        code: &str,
        pkce_verifier: &PkceVerifier,
    ) -> Result<TokenSet> {
        self.exchange_code_at(code, pkce_verifier, Timestamp::now())
            .await
    }

    pub(crate) async fn exchange_code_at(
        &self,
        code: &str,
        pkce_verifier: &PkceVerifier,
        now: Timestamp,
    ) -> Result<TokenSet> {
        self.token_request(
            &[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", &self.redirect_uri),
                ("client_id", &self.client_id),
                ("client_secret", self.client_secret.expose_secret()),
                ("code_verifier", pkce_verifier.expose_secret()),
            ],
            now,
        )
        .await
    }

    /// Exchanges a refresh token for new tokens.
    ///
    /// Oura's refresh tokens are single-use: once this returns, `refresh_token`
    /// no longer works, and the returned set must be saved before anything
    /// else. [`RefreshingTokenSource`](super::RefreshingTokenSource) does this
    /// for you.
    ///
    /// # Errors
    ///
    /// See [token request errors](Self#token-request-errors);
    /// [`OAuthErrorCode::InvalidGrant`](crate::OAuthErrorCode::InvalidGrant)
    /// means the refresh token is spent, revoked or expired.
    pub async fn refresh(&self, refresh_token: &RefreshToken) -> Result<TokenSet> {
        self.refresh_at(refresh_token, Timestamp::now()).await
    }

    pub(crate) async fn refresh_at(
        &self,
        refresh_token: &RefreshToken,
        now: Timestamp,
    ) -> Result<TokenSet> {
        self.token_request(
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token.expose_secret()),
                ("client_id", &self.client_id),
                ("client_secret", self.client_secret.expose_secret()),
            ],
            now,
        )
        .await
    }

    /// Revokes the grant behind `access_token` (`POST /oauth/revoke`), for
    /// example on logout. Delete the stored tokens as well.
    ///
    /// # Errors
    ///
    /// See [token request errors](Self#token-request-errors). Oura answers
    /// [`OAuthErrorCode::InvalidToken`](crate::OAuthErrorCode::InvalidToken)
    /// for a token that is already invalid, which a logout can treat as done.
    pub async fn revoke(&self, access_token: &AccessToken) -> Result<()> {
        let response = self
            .http()?
            .post(&self.revoke_url)
            .query(&[("access_token", access_token.expose_secret())])
            .send()
            .await
            .map_err(Error::transport)?;
        if response.status().is_success() {
            return Ok(());
        }
        Err(oauth_error(response).await)
    }

    async fn token_request(&self, form: &[(&str, &str)], now: Timestamp) -> Result<TokenSet> {
        let response = self
            .http()?
            .post(&self.token_url)
            .form(form)
            .send()
            .await
            .map_err(Error::transport)?;
        if !response.status().is_success() {
            return Err(oauth_error(response).await);
        }
        let body = response.bytes().await.map_err(Error::transport)?;
        let token: TokenResponse = decode(&body)?;
        Ok(TokenSet::from_expires_in(
            AccessToken::new(token.access_token),
            token.refresh_token.map(RefreshToken::new),
            token.expires_in,
            now,
        ))
    }

    fn check_config(&self) -> Result<()> {
        if self.client_id.trim().is_empty() {
            return Err(Error::invalid_config(
                "the OAuth client ID is empty; copy it from https://cloud.ouraring.com/oauth/applications",
            ));
        }
        if self.redirect_uri.trim().is_empty() {
            return Err(Error::invalid_config(
                "the OAuth redirect URI is empty; pass one registered for the application",
            ));
        }
        validate_user_agent(&self.user_agent)
    }

    fn http(&self) -> Result<&reqwest::Client> {
        self.check_config()?;
        if let Some(http) = self.http.get() {
            return Ok(http);
        }
        let http = reqwest::Client::builder()
            .user_agent(&self.user_agent)
            .timeout(self.timeout)
            .build()
            .map_err(|e| {
                Error::invalid_config(format!(
                    "the HTTP client could not be initialized ({e}); check the TLS setup of this system"
                ))
            })?;
        Ok(self.http.get_or_init(|| http))
    }
}

impl fmt::Debug for App {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("App")
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret)
            .field("redirect_uri", &self.redirect_uri)
            .field("user_agent", &self.user_agent)
            .field("timeout", &self.timeout)
            .field("authorize_url", &self.authorize_url)
            .field("token_url", &self.token_url)
            .field("revoke_url", &self.revoke_url)
            .finish_non_exhaustive()
    }
}

fn scope_param(scopes: &[Scope]) -> Result<String> {
    if scopes.is_empty() {
        return Err(Error::invalid_argument(
            "no OAuth scopes requested; pass the scopes the application needs, or Scope::ALL",
        ));
    }
    let mut names: Vec<&str> = Vec::with_capacity(scopes.len());
    for scope in scopes {
        let name = scope.as_str();
        if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c.is_control()) {
            return Err(Error::invalid_argument(format!(
                "the OAuth scope {name:?} is empty or contains whitespace; pass one scope per Scope value"
            )));
        }
        if !names.contains(&name) {
            names.push(name);
        }
    }
    Ok(names.join(" "))
}

/// A successful token response. `scope` is deliberately ignored: Oura marks
/// it as deprecated and unreliable.
#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: Option<u64>,
    refresh_token: Option<String>,
}

/// An RFC 6749 error body, `{"error": "...", "error_description": "..."}`.
#[derive(Deserialize)]
struct OAuthErrorBody {
    error: String,
    error_description: Option<String>,
}

async fn oauth_error(response: reqwest::Response) -> Error {
    let status = response.status().as_u16();
    match response.bytes().await {
        Ok(body) => oauth_error_from_body(status, &body),
        Err(e) => Error::transport(e),
    }
}

fn oauth_error_from_body(status: u16, body: &[u8]) -> Error {
    match serde_json::from_slice::<OAuthErrorBody>(body) {
        Ok(parsed) => Error::OAuth {
            error: OAuthErrorCode::from(parsed.error.as_str()),
            description: parsed.error_description,
        },
        Err(_) => Error::Api {
            status,
            body: truncated(body),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App::new(
            "my-client",
            ClientSecret::new("client-secret-value"),
            "http://localhost:8080/callback",
        )
    }

    fn query(url: &str) -> Vec<(String, String)> {
        reqwest::Url::parse(url)
            .unwrap()
            .query_pairs()
            .into_owned()
            .collect()
    }

    #[test]
    fn authorize_url_has_exactly_the_documented_parameters() {
        let request = app()
            .authorize(&[Scope::Daily, Scope::Heartrate, Scope::Daily])
            .unwrap();
        assert!(
            request
                .url()
                .starts_with("https://cloud.ouraring.com/oauth/authorize?"),
            "{}",
            request.url()
        );
        assert!(
            request.url().contains("scope=daily%20heartrate&"),
            "{}",
            request.url()
        );
        assert!(!request.url().contains('+'), "{}", request.url());
        let challenge = request.pkce_verifier().challenge();
        let expected: Vec<(String, String)> = [
            ("response_type", "code"),
            ("client_id", "my-client"),
            ("redirect_uri", "http://localhost:8080/callback"),
            ("scope", "daily heartrate"),
            ("state", request.state()),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
        assert_eq!(query(request.url()), expected);
        assert!(!request.url().contains("client-secret-value"));
        assert!(
            !request
                .url()
                .contains(request.pkce_verifier().expose_secret())
        );
    }

    #[test]
    fn every_authorize_call_has_fresh_high_entropy_state_and_verifier() {
        let app = app();
        let a = app.authorize(Scope::ALL).unwrap();
        let b = app.authorize(Scope::ALL).unwrap();
        assert_ne!(a.state(), b.state());
        assert_ne!(a.pkce_verifier(), b.pkce_verifier());
        // 43 base64url characters carry 258 bits; at least 128 are required.
        assert!(a.state().len() * 6 >= 256, "{}", a.state());
        assert!(
            a.state()
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        );
    }

    #[test]
    fn authorize_rejects_empty_and_malformed_scopes() {
        let err = app().authorize(&[]).unwrap_err();
        assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
        assert!(err.to_string().contains("Scope::ALL"), "{err}");
        let err = app().authorize(&[Scope::from("daily email")]).unwrap_err();
        assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
        let err = app().authorize(&[Scope::from("")]).unwrap_err();
        assert!(matches!(err, Error::InvalidArgument { .. }), "{err:?}");
    }

    #[test]
    fn invalid_endpoints_are_rejected_by_with_endpoints() {
        let err = app()
            .with_endpoints(AUTHORIZE_URL, "ftp://example.com/token", REVOKE_URL)
            .unwrap_err();
        assert!(matches!(err, Error::InvalidConfig { .. }), "{err:?}");
        assert!(err.to_string().contains("token URL"), "{err}");
        for (urls, name) in [
            (["not a url", TOKEN_URL, REVOKE_URL], "authorize URL"),
            (
                [AUTHORIZE_URL, "https://a.example/t?x=1", REVOKE_URL],
                "token URL",
            ),
            (
                [AUTHORIZE_URL, TOKEN_URL, "https://u:p@a.example/t"],
                "revoke URL",
            ),
        ] {
            let err = app().with_endpoints(urls[0], urls[1], urls[2]).unwrap_err();
            assert!(
                matches!(err, Error::InvalidConfig { .. }),
                "{urls:?}: {err:?}"
            );
            assert!(err.to_string().contains(name), "{err}");
        }
        let app = app()
            .with_endpoints(
                "http://127.0.0.1:1/authorize",
                "http://127.0.0.1:1/token",
                "http://127.0.0.1:1/revoke",
            )
            .unwrap();
        assert!(
            app.authorize(Scope::ALL)
                .unwrap()
                .url()
                .starts_with("http://127.0.0.1:1/authorize?")
        );
    }

    #[test]
    fn invalid_credentials_and_user_agent_are_reported_on_use() {
        let err = app()
            .with_user_agent("bad\nagent")
            .authorize(Scope::ALL)
            .unwrap_err();
        assert!(matches!(err, Error::InvalidConfig { .. }), "{err:?}");
        let err = App::new("", ClientSecret::new("s"), "http://localhost/cb")
            .authorize(Scope::ALL)
            .unwrap_err();
        assert!(err.to_string().contains("client ID"), "{err}");
        let err = App::new("id", ClientSecret::new("s"), " ")
            .authorize(Scope::ALL)
            .unwrap_err();
        assert!(err.to_string().contains("redirect URI"), "{err}");
    }

    #[test]
    fn debug_redacts_the_client_secret_and_verifier() {
        let app = app();
        let debug = format!("{app:?}");
        assert!(!debug.contains("client-secret-value"), "{debug}");
        assert!(debug.contains("my-client"), "{debug}");
        let request = app.authorize(Scope::ALL).unwrap();
        let debug = format!("{request:?}");
        assert!(
            !debug.contains(request.pkce_verifier().expose_secret()),
            "{debug}"
        );
    }

    #[test]
    fn error_bodies_map_to_oauth_or_api_errors() {
        // The shape Oura's token endpoint returned to a probe on 2026-12-05.
        let body = br#"{"status": 400, "error": "invalid_client", "error_description": "Invalid client_id."}"#;
        assert!(matches!(
            oauth_error_from_body(400, body),
            Error::OAuth { error: OAuthErrorCode::InvalidClient, description }
                if description.as_deref() == Some("Invalid client_id.")
        ));
        assert!(matches!(
            oauth_error_from_body(400, br#"{"error":"invalid_grant"}"#),
            Error::OAuth {
                error: OAuthErrorCode::InvalidGrant,
                description: None
            }
        ));
        // A code this crate does not know keeps its spelling.
        assert!(matches!(
            oauth_error_from_body(400, br#"{"error":"slow_down"}"#),
            Error::OAuth { error: OAuthErrorCode::Unknown(code), .. } if code.as_str() == "slow_down"
        ));
        assert!(matches!(
            oauth_error_from_body(502, b"<html>Bad Gateway</html>"),
            Error::Api { status: 502, body } if body == "<html>Bad Gateway</html>"
        ));
    }
}

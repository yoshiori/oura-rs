use std::fmt;
use std::sync::OnceLock;
use std::time::Duration;

use reqwest::Method;
use reqwest::header::{CONTENT_TYPE, HeaderValue};
use serde::Serialize;

use super::{CreateSubscription, Subscription, UpdateSubscription};
use crate::auth::ClientSecret;
use crate::client::{DEFAULT_TIMEOUT, DEFAULT_USER_AGENT, parse_http_url, validate_user_agent};
use crate::endpoint::validate_document_id;
use crate::http::{decode_response, error_from_response};
use crate::{Error, Result};

const DEFAULT_BASE_URL: &str = "https://api.ouraring.com";
const SUBSCRIPTION_PATH: &str = "/v2/webhook/subscription";
const RENEW_PATH: &str = "/v2/webhook/subscription/renew";
const CLIENT_ID_HEADER: &str = "x-client-id";
const CLIENT_SECRET_HEADER: &str = "x-client-secret";
const APPLICATIONS_URL: &str = "https://cloud.ouraring.com/oauth/applications";

/// Manages an application's webhook subscriptions (`/v2/webhook/subscription`).
///
/// Authenticates with the OAuth application's client ID and secret, sent as
/// the `x-client-id` and `x-client-secret` headers; no user token is
/// involved. Configuration errors (an invalid base URL, user agent or
/// credentials) are reported by every call as [`Error::InvalidConfig`],
/// without sending a request.
///
/// `Debug` redacts the client secret. Cloning is cheap; clones made after the
/// first request share its connection pool.
///
/// # Panics
///
/// Polling the future of a request outside a Tokio 1.x runtime panics.
#[derive(Clone)]
pub struct Admin {
    client_id: String,
    client_secret: ClientSecret,
    user_agent: String,
    timeout: Duration,
    base_url: String,
    base_url_error: Option<String>,
    http: OnceLock<reqwest::Client>,
}

impl Admin {
    /// Uses the credentials of an application registered at
    /// <https://cloud.ouraring.com/oauth/applications>.
    ///
    /// The secret is a [`ClientSecret`], not a string, so that it cannot be
    /// swapped with the client ID by accident:
    ///
    /// ```
    /// use ouraring::ClientSecret;
    /// use ouraring::webhook::Admin;
    ///
    /// let admin = Admin::new("my-client-id", ClientSecret::new("my-client-secret"));
    /// # let _ = admin;
    /// ```
    ///
    /// ```compile_fail
    /// let admin = ouraring::webhook::Admin::new("my-client-id", "my-client-secret");
    /// ```
    pub fn new(client_id: impl Into<String>, client_secret: ClientSecret) -> Self {
        Self {
            client_id: client_id.into(),
            client_secret,
            user_agent: DEFAULT_USER_AGENT.to_owned(),
            timeout: DEFAULT_TIMEOUT,
            base_url: DEFAULT_BASE_URL.to_owned(),
            base_url_error: None,
            http: OnceLock::new(),
        }
    }

    /// Overrides the `User-Agent` header (default `ouraring/<version>`).
    pub fn with_user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self.http = OnceLock::new();
        self
    }

    /// Sets the total timeout of each request (default 30 seconds).
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self.http = OnceLock::new();
        self
    }

    /// Overrides the API origin (default `https://api.ouraring.com`), for
    /// tests or proxies. Must be an `http` or `https` URL without
    /// credentials, query or fragment; a path prefix is kept.
    pub fn with_base_url(mut self, base_url: &str) -> Self {
        match parse_http_url(base_url) {
            Ok(url) => {
                self.base_url = url.as_str().trim_end_matches('/').to_owned();
                self.base_url_error = None;
            }
            Err(why) => {
                self.base_url = base_url.to_owned();
                self.base_url_error = Some(format!(
                    "the webhook base URL {base_url:?} {why}; pass an http(s) origin such as \
                     {DEFAULT_BASE_URL}"
                ));
            }
        }
        self
    }

    /// The application's client ID.
    pub fn client_id(&self) -> &str {
        &self.client_id
    }

    /// Lists the application's subscriptions
    /// (`GET /v2/webhook/subscription`). The list is not paginated.
    pub async fn list(&self) -> Result<Vec<Subscription>> {
        self.json(Method::GET, SUBSCRIPTION_PATH.to_owned(), None)
            .await
    }

    /// Creates a subscription (`POST /v2/webhook/subscription`).
    ///
    /// Oura verifies the callback URL before answering; see the
    /// [module documentation](super#receiving-events).
    pub async fn create(&self, request: &CreateSubscription) -> Result<Subscription> {
        let body = json_body(request)?;
        self.json(Method::POST, SUBSCRIPTION_PATH.to_owned(), Some(body))
            .await
    }

    /// Fetches one subscription (`GET /v2/webhook/subscription/{id}`).
    pub async fn get(&self, id: &str) -> Result<Subscription> {
        self.json(Method::GET, subscription_path(SUBSCRIPTION_PATH, id)?, None)
            .await
    }

    /// Changes a subscription (`PUT /v2/webhook/subscription/{id}`).
    pub async fn update(&self, id: &str, request: &UpdateSubscription) -> Result<Subscription> {
        let path = subscription_path(SUBSCRIPTION_PATH, id)?;
        let body = json_body(request)?;
        self.json(Method::PUT, path, Some(body)).await
    }

    /// Extends a subscription's
    /// [`expiration_time`](Subscription::expiration_time)
    /// (`PUT /v2/webhook/subscription/renew/{id}`).
    pub async fn renew(&self, id: &str) -> Result<Subscription> {
        self.json(Method::PUT, subscription_path(RENEW_PATH, id)?, None)
            .await
    }

    /// Deletes a subscription (`DELETE /v2/webhook/subscription/{id}`).
    pub async fn delete(&self, id: &str) -> Result<()> {
        self.send(
            Method::DELETE,
            subscription_path(SUBSCRIPTION_PATH, id)?,
            None,
        )
        .await?;
        Ok(())
    }

    async fn json<T: serde::de::DeserializeOwned>(
        &self,
        method: Method,
        path: String,
        body: Option<Vec<u8>>,
    ) -> Result<T> {
        decode_response(self.send(method, path, body).await?).await
    }

    async fn send(
        &self,
        method: Method,
        path: String,
        body: Option<Vec<u8>>,
    ) -> Result<reqwest::Response> {
        let (http, client_id, client_secret) = self.prepare()?;
        let mut request = http
            .request(method, format!("{}{path}", self.base_url))
            .header(CLIENT_ID_HEADER, client_id)
            .header(CLIENT_SECRET_HEADER, client_secret);
        if let Some(body) = body {
            request = request
                .header(CONTENT_TYPE, HeaderValue::from_static("application/json"))
                .body(body);
        }
        let response = request.send().await.map_err(Error::transport)?;
        if response.status().is_success() {
            return Ok(response);
        }
        Err(error_from_response(response).await)
    }

    /// Checks the configuration and returns the HTTP client and the two
    /// credential headers.
    fn prepare(&self) -> Result<(&reqwest::Client, HeaderValue, HeaderValue)> {
        if let Some(message) = &self.base_url_error {
            return Err(Error::invalid_config(message.clone()));
        }
        let client_id = credential_header(&self.client_id, "client ID")?;
        let mut client_secret =
            credential_header(self.client_secret.expose_secret(), "client secret")?;
        client_secret.set_sensitive(true);
        validate_user_agent(&self.user_agent)?;
        Ok((self.http()?, client_id, client_secret))
    }

    fn http(&self) -> Result<&reqwest::Client> {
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

impl fmt::Debug for Admin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Admin")
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret)
            .field("user_agent", &self.user_agent)
            .field("timeout", &self.timeout)
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

/// A credential as a header value; the error never contains the value.
fn credential_header(value: &str, name: &str) -> Result<HeaderValue> {
    if value.trim().is_empty() {
        return Err(Error::invalid_config(format!(
            "the webhook {name} is empty; copy it from {APPLICATIONS_URL}"
        )));
    }
    HeaderValue::from_str(value).map_err(|_| {
        Error::invalid_config(format!(
            "the webhook {name} is not a valid HTTP header value; copy it again from \
             {APPLICATIONS_URL} without line breaks or other control characters"
        ))
    })
}

fn subscription_path(prefix: &str, id: &str) -> Result<String> {
    validate_document_id(id)?;
    Ok(format!("{prefix}/{id}"))
}

fn json_body(request: &impl Serialize) -> Result<Vec<u8>> {
    serde_json::to_vec(request).map_err(|e| {
        Error::invalid_argument(format!(
            "the webhook request could not be encoded as JSON ({e}); please report it"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_redacts_the_client_secret() {
        let admin = Admin::new("my-client", ClientSecret::new("very-secret-client"));
        let debug = format!("{admin:?}");
        assert!(!debug.contains("very-secret-client"), "{debug}");
        assert!(debug.contains("my-client"), "{debug}");
    }

    #[test]
    fn secret_header_is_marked_sensitive() {
        // Sensitive values are hidden from hyper's `Debug` and never indexed
        // by HTTP/2 header compression.
        let (_, client_id, client_secret) = Admin::new("id", ClientSecret::new("secret"))
            .prepare()
            .unwrap();
        assert!(client_secret.is_sensitive());
        assert!(!client_id.is_sensitive());
    }

    #[test]
    fn base_url_is_validated_and_normalized() {
        let admin = Admin::new("id", ClientSecret::new("secret"))
            .with_base_url("http://127.0.0.1:8080/proxy/");
        assert_eq!(admin.base_url, "http://127.0.0.1:8080/proxy");
        assert!(admin.prepare().is_ok());
        for bad in [
            "",
            "api.ouraring.com",
            "ftp://api.ouraring.com",
            "https://user:pw@api.ouraring.com",
            "https://api.ouraring.com/?x=1",
        ] {
            let err = Admin::new("id", ClientSecret::new("secret"))
                .with_base_url(bad)
                .prepare()
                .unwrap_err();
            assert!(matches!(err, Error::InvalidConfig { .. }), "{bad}: {err:?}");
            assert!(err.to_string().contains("base URL"), "{err}");
        }
        let fixed = Admin::new("id", ClientSecret::new("secret"))
            .with_base_url("nope")
            .with_base_url(DEFAULT_BASE_URL);
        assert!(fixed.prepare().is_ok());
    }

    #[test]
    fn invalid_credentials_are_config_errors_without_the_value() {
        for (id, secret, needle) in [
            ("", "secret", "client ID is empty"),
            ("id", " ", "client secret is empty"),
            ("bad\nid", "secret", "client ID is not a valid"),
            ("id", "very-secret\nvalue", "client secret is not a valid"),
        ] {
            let err = Admin::new(id, ClientSecret::new(secret))
                .prepare()
                .unwrap_err();
            assert!(matches!(err, Error::InvalidConfig { .. }), "{err:?}");
            let message = err.to_string();
            assert!(message.contains(needle), "{message}");
            assert!(!message.contains("very-secret"), "{message}");
        }
        let err = Admin::new("id", ClientSecret::new("secret"))
            .with_user_agent("bad\nagent")
            .prepare()
            .unwrap_err();
        assert!(matches!(err, Error::InvalidConfig { .. }), "{err:?}");
    }

    #[test]
    fn ids_are_validated_before_building_the_path() {
        assert_eq!(
            subscription_path(RENEW_PATH, "5d3fe17b-f880-4d93-b9b6-afbfb76c1e78").unwrap(),
            "/v2/webhook/subscription/renew/5d3fe17b-f880-4d93-b9b6-afbfb76c1e78"
        );
        for bad in ["", "..", "a/b", "a?b", "a b", "%2e"] {
            assert!(
                matches!(
                    subscription_path(SUBSCRIPTION_PATH, bad),
                    Err(Error::InvalidArgument { .. })
                ),
                "{bad:?}"
            );
        }
    }
}

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use crate::auth::{DynTokenSource, StaticToken, TokenSource};
use crate::endpoint::{Collection, Listing, Raw, Series};
use crate::models::{
    DailyActivity, DailyCardiovascularAge, DailyReadiness, DailyResilience, DailySleep, DailySpo2,
    DailyStress, EnhancedTag, HeartRate, PersonalInfo, RestModePeriod, RingBatteryLevel,
    RingConfiguration, Session, Sleep, SleepTime, Tag, Vo2Max, Workout,
};
use crate::{Error, Result, RetryPolicy};

const DEFAULT_BASE_URL: &str = "https://api.ouraring.com";
pub(crate) const DEFAULT_USER_AGENT: &str = concat!("ouraring/", env!("CARGO_PKG_VERSION"));
pub(crate) const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const COLLECTION_PREFIX: &str = "/v2/usercollection";
const SANDBOX_COLLECTION_PREFIX: &str = "/v2/sandbox/usercollection";
/// Oura's sandbox accepts any non-empty bearer token.
const SANDBOX_TOKEN: &str = "sandbox";

/// A client for the Oura API v2.
///
/// Cloning is cheap (the state is shared behind an `Arc`), and a `Client` can
/// be sent to and shared between tasks. Build one with [`Client::builder`],
/// or use [`Client::sandbox`] for Oura's fake-data sandbox.
///
/// Building a `Client` needs no runtime, but its requests need a Tokio 1.x
/// runtime with IO and time enabled.
///
/// # Panics
///
/// Polling a request future panics outside a Tokio 1.x runtime, and inside
/// one that lacks the IO or the time driver.
#[derive(Clone)]
pub struct Client {
    pub(crate) inner: Arc<Inner>,
}

pub(crate) struct Inner {
    pub(crate) http: reqwest::Client,
    pub(crate) base_url: String,
    pub(crate) collection_prefix: &'static str,
    pub(crate) tokens: Box<dyn DynTokenSource>,
    pub(crate) retry: RetryPolicy,
}

impl Client {
    /// Starts configuring a client.
    pub fn builder() -> ClientBuilder {
        ClientBuilder::default()
    }

    /// A client for Oura's sandbox, which serves fake data and needs no token.
    ///
    /// Typed endpoints use the `/v2/sandbox/usercollection` prefix. The
    /// sandbox never paginates and has no `personal_info`, so
    /// [`personal_info`](Self::personal_info) fails without a request.
    ///
    /// # Panics
    ///
    /// Panics if the TLS backend cannot be initialized, like
    /// `reqwest::Client::new`. Use
    /// `Client::builder().sandbox(true).build()` to get an error instead.
    pub fn sandbox() -> Client {
        Client::builder()
            .sandbox(true)
            .build()
            .expect("the default sandbox configuration is valid; only TLS initialization can fail")
    }

    /// Daily activity: steps, calories, MET and the activity score
    /// (`daily_activity`).
    pub fn daily_activity(&self) -> Collection<DailyActivity> {
        Collection::new(self.clone())
    }

    /// Daily cardiovascular age (`daily_cardiovascular_age`).
    pub fn daily_cardiovascular_age(&self) -> Collection<DailyCardiovascularAge> {
        Collection::new(self.clone())
    }

    /// Daily readiness scores (`daily_readiness`).
    pub fn daily_readiness(&self) -> Collection<DailyReadiness> {
        Collection::new(self.clone())
    }

    /// Daily resilience (`daily_resilience`).
    pub fn daily_resilience(&self) -> Collection<DailyResilience> {
        Collection::new(self.clone())
    }

    /// Daily sleep scores (`daily_sleep`).
    pub fn daily_sleep(&self) -> Collection<DailySleep> {
        Collection::new(self.clone())
    }

    /// Daily SpO2, blood oxygen saturation (`daily_spo2`).
    pub fn daily_spo2(&self) -> Collection<DailySpo2> {
        Collection::new(self.clone())
    }

    /// Daily stress (`daily_stress`).
    pub fn daily_stress(&self) -> Collection<DailyStress> {
        Collection::new(self.clone())
    }

    /// Tags added in the Oura app (`enhanced_tag`).
    pub fn enhanced_tag(&self) -> Collection<EnhancedTag> {
        Collection::new(self.clone())
    }

    /// Heart rate samples (`heartrate`).
    pub fn heartrate(&self) -> Series<HeartRate> {
        Series::new(self.clone())
    }

    /// Fetches the user's personal information (`personal_info`).
    ///
    /// # Errors
    ///
    /// Any [error of a request](Error#errors-of-a-request), and
    /// [`Error::InvalidArgument`], without sending a request, in sandbox mode:
    /// the sandbox has no `personal_info` endpoint.
    pub async fn personal_info(&self) -> Result<PersonalInfo> {
        if self.is_sandbox() {
            return Err(Error::invalid_argument(
                "the Oura sandbox has no personal_info endpoint; use a client with a real \
                 access token (not sandbox mode) to read personal information",
            ));
        }
        self.get_json(&format!("{COLLECTION_PREFIX}/personal_info"), &[])
            .await
    }

    /// Rest mode periods (`rest_mode_period`).
    pub fn rest_mode_period(&self) -> Collection<RestModePeriod> {
        Collection::new(self.clone())
    }

    /// Ring battery level samples (`ring_battery_level`).
    pub fn ring_battery_level(&self) -> Series<RingBatteryLevel> {
        Series::new(self.clone())
    }

    /// The user's rings: color, design, hardware and firmware
    /// (`ring_configuration`).
    pub fn ring_configuration(&self) -> Listing<RingConfiguration> {
        Listing::new(self.clone())
    }

    /// Sessions, called Moments in the Oura app: meditation, breathing and
    /// so on (`session`).
    pub fn session(&self) -> Collection<Session> {
        Collection::new(self.clone())
    }

    /// Sleep periods with their details; a day can have several (`sleep`).
    pub fn sleep(&self) -> Collection<Sleep> {
        Collection::new(self.clone())
    }

    /// Recommended bedtimes (`sleep_time`).
    pub fn sleep_time(&self) -> Collection<SleepTime> {
        Collection::new(self.clone())
    }

    /// Notes with tags added in the Oura app (`tag`).
    pub fn tag(&self) -> Collection<Tag> {
        Collection::new(self.clone())
    }

    /// VO2 max estimates (`vO2_max`).
    pub fn vo2_max(&self) -> Collection<Vo2Max> {
        Collection::new(self.clone())
    }

    /// Workouts (`workout`).
    pub fn workout(&self) -> Collection<Workout> {
        Collection::new(self.clone())
    }

    /// Untyped access to any endpoint, returning `serde_json::Value`.
    pub fn raw(&self) -> Raw {
        Raw::new(self.clone())
    }

    pub(crate) fn typed_path(&self, path: &str) -> String {
        format!("{}/{}", self.inner.collection_prefix, path)
    }

    fn is_sandbox(&self) -> bool {
        self.inner.collection_prefix == SANDBOX_COLLECTION_PREFIX
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("base_url", &self.inner.base_url)
            .field("collection_prefix", &self.inner.collection_prefix)
            .field("retry", &self.inner.retry)
            .finish_non_exhaustive()
    }
}

/// Configures and builds a [`Client`].
///
/// ```no_run
/// use std::time::Duration;
/// use ouraring::{Client, RetryPolicy};
///
/// let client = Client::builder()
///     .access_token("my-oauth-access-token")
///     .user_agent("my-app/1.0")
///     .timeout(Duration::from_secs(10))
///     .retry(RetryPolicy::none())
///     .build()?;
/// # Ok::<(), ouraring::Error>(())
/// ```
#[must_use = "a ClientBuilder does nothing until build() is called"]
pub struct ClientBuilder {
    tokens: Option<Box<dyn DynTokenSource>>,
    sandbox: bool,
    base_url: String,
    user_agent: String,
    timeout: Duration,
    connect_timeout: Option<Duration>,
    retry: RetryPolicy,
}

impl Default for ClientBuilder {
    fn default() -> Self {
        Self {
            tokens: None,
            sandbox: false,
            base_url: DEFAULT_BASE_URL.to_owned(),
            user_agent: DEFAULT_USER_AGENT.to_owned(),
            timeout: DEFAULT_TIMEOUT,
            connect_timeout: None,
            retry: RetryPolicy::default(),
        }
    }
}

impl ClientBuilder {
    /// Uses a fixed access token. Shorthand for
    /// `token_source(StaticToken::new(token))`.
    pub fn access_token(self, token: impl Into<String>) -> Self {
        self.token_source(StaticToken::new(token))
    }

    /// Uses `source` to obtain (and renew) access tokens. Replaces any
    /// earlier [`access_token`](Self::access_token).
    pub fn token_source(mut self, source: impl TokenSource) -> Self {
        self.tokens = Some(Box::new(source));
        self
    }

    /// Talks to the sandbox (`/v2/sandbox/usercollection`) instead of real
    /// user data. Without a token source, a dummy token is sent.
    pub fn sandbox(mut self, sandbox: bool) -> Self {
        self.sandbox = sandbox;
        self
    }

    /// Overrides the API origin (default `https://api.ouraring.com`), for
    /// tests or proxies. Must be an `http` or `https` URL without query or
    /// fragment; a path prefix is kept.
    pub fn base_url(mut self, base_url: &str) -> Self {
        self.base_url = base_url.to_owned();
        self
    }

    /// Overrides the `User-Agent` header (default `ouraring/<version>`). Oura
    /// asks every application to identify itself, for example `my-app/1.0`.
    pub fn user_agent(mut self, user_agent: impl Into<String>) -> Self {
        self.user_agent = user_agent.into();
        self
    }

    /// Sets the total timeout of each HTTP request (default 30 seconds).
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Sets the timeout for establishing a connection (default: none beyond
    /// [`timeout`](Self::timeout)).
    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = Some(timeout);
        self
    }

    /// Sets how HTTP 429 responses are retried (default
    /// [`RetryPolicy::default()`]).
    pub fn retry(mut self, policy: RetryPolicy) -> Self {
        self.retry = policy;
        self
    }

    /// Builds the client.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidConfig`] if no token source is set (outside
    /// sandbox mode), the base URL or user agent is invalid, or the HTTP
    /// client cannot be initialized.
    pub fn build(self) -> Result<Client> {
        let base_url = validate_base_url(&self.base_url)?;
        validate_user_agent(&self.user_agent)?;
        let tokens = match (self.tokens, self.sandbox) {
            (Some(tokens), _) => tokens,
            (None, true) => Box::new(StaticToken::new(SANDBOX_TOKEN)),
            (None, false) => {
                return Err(Error::invalid_config(
                    "no access token configured; call ClientBuilder::access_token or \
                     ClientBuilder::token_source, or use sandbox(true) for fake data",
                ));
            }
        };
        let mut http = reqwest::Client::builder()
            .user_agent(self.user_agent)
            .timeout(self.timeout);
        if let Some(connect_timeout) = self.connect_timeout {
            http = http.connect_timeout(connect_timeout);
        }
        let http = http.build().map_err(|e| {
            Error::invalid_config(format!(
                "the HTTP client could not be initialized ({e}); check the TLS setup of this system"
            ))
        })?;
        Ok(Client {
            inner: Arc::new(Inner {
                http,
                base_url,
                collection_prefix: if self.sandbox {
                    SANDBOX_COLLECTION_PREFIX
                } else {
                    COLLECTION_PREFIX
                },
                tokens,
                retry: self.retry,
            }),
        })
    }
}

impl fmt::Debug for ClientBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClientBuilder")
            .field("token_source", &self.tokens.as_ref().map(|_| "<set>"))
            .field("sandbox", &self.sandbox)
            .field("base_url", &self.base_url)
            .field("user_agent", &self.user_agent)
            .field("timeout", &self.timeout)
            .field("connect_timeout", &self.connect_timeout)
            .field("retry", &self.retry)
            .finish()
    }
}

fn validate_base_url(base_url: &str) -> Result<String> {
    let url = parse_http_url(base_url).map_err(|why| {
        Error::invalid_config(format!(
            "base URL {base_url:?} {why}; pass an http(s) origin such as https://api.ouraring.com"
        ))
    })?;
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

/// Parses an absolute http(s) URL with a host and no credentials, query or
/// fragment; the error says what is wrong with it.
pub(crate) fn parse_http_url(raw: &str) -> std::result::Result<reqwest::Url, &'static str> {
    let url = reqwest::Url::parse(raw).map_err(|_| "is not a valid URL")?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("must use http or https");
    }
    if url.host_str().is_none() {
        return Err("has no host");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("must not contain credentials");
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("must not have a query or fragment");
    }
    Ok(url)
}

pub(crate) fn validate_user_agent(user_agent: &str) -> Result<()> {
    if user_agent.trim().is_empty() {
        return Err(Error::invalid_config(
            "the user agent is empty; Oura requires one, such as `my-app/1.0`",
        ));
    }
    reqwest::header::HeaderValue::from_str(user_agent).map_err(|_| {
        Error::invalid_config(
            "the user agent is not a valid HTTP header value; use visible ASCII such as `my-app/1.0`",
        )
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_without_token_fails_outside_sandbox() {
        let err = Client::builder().build().unwrap_err();
        assert!(matches!(err, Error::InvalidConfig { .. }), "{err:?}");
        assert!(err.to_string().contains("access_token"), "{err}");
    }

    #[test]
    fn sandbox_needs_no_token_and_uses_sandbox_prefix() {
        let client = Client::sandbox();
        assert_eq!(
            client.typed_path("daily_sleep"),
            "/v2/sandbox/usercollection/daily_sleep"
        );
        let client = Client::builder().access_token("t").build().unwrap();
        assert_eq!(
            client.typed_path("daily_sleep"),
            "/v2/usercollection/daily_sleep"
        );
    }

    #[test]
    fn base_url_is_validated_and_normalized() {
        let ok = |s: &str| validate_base_url(s).unwrap();
        assert_eq!(ok("https://api.ouraring.com"), "https://api.ouraring.com");
        assert_eq!(ok("https://api.ouraring.com/"), "https://api.ouraring.com");
        assert_eq!(
            ok("http://127.0.0.1:8080/proxy/"),
            "http://127.0.0.1:8080/proxy"
        );
        for bad in [
            "",
            "api.ouraring.com",
            "ftp://api.ouraring.com",
            "https://user:pw@api.ouraring.com",
            "https://api.ouraring.com/?x=1",
            "https://api.ouraring.com/#x",
        ] {
            assert!(validate_base_url(bad).is_err(), "accepted {bad:?}");
        }
    }

    #[test]
    fn user_agent_is_validated() {
        assert!(validate_user_agent(DEFAULT_USER_AGENT).is_ok());
        assert!(validate_user_agent("").is_err());
        assert!(validate_user_agent("bad\nagent").is_err());
    }

    #[test]
    fn debug_output_has_no_token() {
        let builder = Client::builder().access_token("very-secret-token");
        assert!(!format!("{builder:?}").contains("very-secret-token"));
        let client = builder.build().unwrap();
        assert!(!format!("{client:?}").contains("very-secret-token"));
    }
}

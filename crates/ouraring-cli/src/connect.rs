//! Builds the library's `App` and `Client` from the configuration.

use ouraring::oauth::{App, FileTokenStore, RefreshingTokenSource};
use ouraring::{Client, ClientSecret};

use crate::config::{API_BASE_URL, AUTHORIZE_URL, Config, Env, REVOKE_URL, TOKEN_URL};
use crate::error::CliError;

pub const USER_AGENT: &str = concat!("ouraring-cli/", env!("CARGO_PKG_VERSION"));

/// Oura's OAuth endpoints, used for any override that is not set.
const DEFAULT_AUTHORIZE_URL: &str = "https://cloud.ouraring.com/oauth/authorize";
const DEFAULT_TOKEN_URL: &str = "https://api.ouraring.com/oauth/token";
const DEFAULT_REVOKE_URL: &str = "https://api.ouraring.com/oauth/revoke";

/// The registered application, with the OAuth endpoint overrides applied.
pub fn app(config: &Config, env: &Env) -> Result<App, CliError> {
    let credentials = &config.credentials;
    let app = App::new(
        credentials.client_id()?,
        ClientSecret::new(credentials.client_secret()?),
        credentials.redirect_uri.clone(),
    )
    .with_user_agent(USER_AGENT);
    let overrides = [AUTHORIZE_URL, TOKEN_URL, REVOKE_URL].map(|key| env.get(key));
    if overrides.iter().all(Option::is_none) {
        return Ok(app);
    }
    let [authorize, token, revoke] = overrides;
    Ok(app.with_endpoints(
        authorize.unwrap_or(DEFAULT_AUTHORIZE_URL),
        token.unwrap_or(DEFAULT_TOKEN_URL),
        revoke.unwrap_or(DEFAULT_REVOKE_URL),
    )?)
}

/// A client for the user's data, refreshing the stored tokens as needed.
pub fn client(config: &Config, env: &Env) -> Result<Client, CliError> {
    let source =
        RefreshingTokenSource::new(app(config, env)?, FileTokenStore::new(config.token_file()));
    let mut builder = Client::builder()
        .token_source(source)
        .user_agent(USER_AGENT);
    if let Some(base_url) = env.get(API_BASE_URL) {
        builder = builder.base_url(base_url);
    }
    Ok(builder.build()?)
}

/// A client for Oura's sandbox; needs no configuration.
pub fn sandbox_client(env: &Env) -> Result<Client, CliError> {
    let mut builder = Client::builder().sandbox(true).user_agent(USER_AGENT);
    if let Some(base_url) = env.get(API_BASE_URL) {
        builder = builder.base_url(base_url);
    }
    Ok(builder.build()?)
}

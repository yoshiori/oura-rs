//! OAuth2 login, token storage and automatic token refresh.
//!
//! Oura uses the OAuth2 authorization-code flow. This module runs it with
//! PKCE (`S256`) and a random `state`, stores the resulting tokens, and keeps
//! them fresh for a [`Client`](crate::Client).
//!
//! 1. Register an application at <https://cloud.ouraring.com/oauth/applications>
//!    and describe it with [`App`].
//! 2. [`App::authorize`] gives the URL to open in the user's browser.
//! 3. After the user approves, Oura redirects to your redirect URI;
//!    [`parse_redirect`] checks the `state` and extracts the code.
//! 4. [`App::exchange_code`] turns the code into a [`TokenSet`]; save it in a
//!    [`TokenStore`] such as [`FileTokenStore`].
//! 5. A [`RefreshingTokenSource`] then supplies access tokens to the
//!    [`Client`](crate::Client) and refreshes them when needed.
//!
//! ```no_run
//! use ouraring::{Client, ClientSecret};
//! use ouraring::jiff::{ToSpan as _, civil::Date};
//! use ouraring::oauth::{App, FileTokenStore, RefreshingTokenSource, Scope, TokenStore, parse_redirect};
//!
//! # async fn run(read_redirect_from_user: impl Fn() -> String, today: Date) -> ouraring::Result<()> {
//! let app = App::new(
//!     "my-client-id",
//!     ClientSecret::new("my-client-secret"),
//!     "http://localhost:8080/callback",
//! )
//! .with_user_agent("my-app/1.0");
//!
//! // Once per user: log in.
//! let login = app.authorize(&[Scope::Daily, Scope::Heartrate])?;
//! println!("Open {}", login.url());
//! let redirect = read_redirect_from_user(); // e.g. pasted from the browser
//! let code = parse_redirect(&redirect, login.state())?;
//! let tokens = app.exchange_code(&code, login.pkce_verifier()).await?;
//! let store = FileTokenStore::new("/home/me/.config/my-app/oura-tokens.json");
//! store.save(&tokens).await?;
//!
//! // Every run afterwards: use (and refresh) the stored tokens.
//! let client = Client::builder()
//!     .token_source(RefreshingTokenSource::new(app, store))
//!     .user_agent("my-app/1.0")
//!     .build()?;
//! // The last 7 days, today (in the user's time zone) included.
//! let days = client
//!     .daily_sleep()
//!     .list(today.saturating_sub(6.days())..=today)
//!     .all()
//!     .await?;
//! # let _ = days;
//! # Ok(()) }
//! ```
//!
//! # Security notes
//!
//! - **What is written where.** Only a [`TokenStore`] writes tokens. A
//!   [`FileTokenStore`] writes the access token, the refresh token and the
//!   expiry as plain JSON to the file you name (mode `0600`, new parent
//!   directories `0700` on Unix; other platforms rely on the directory's
//!   permissions), plus an empty `<file>.lock` next to it. Serializing a
//!   [`TokenSet`] yourself exposes the same secrets.
//! - **Nothing is logged.** Tokens, the client secret and the PKCE verifier
//!   are redacted in `Debug`, have no `Display`, and never appear in errors.
//! - **Refresh tokens are single-use.** Each refresh returns a new refresh
//!   token and invalidates the old one, so new tokens must be saved before
//!   anything else; losing them means logging in again.
//!   [`RefreshingTokenSource`] saves before it hands out a token. If you call
//!   [`App::refresh`] yourself, do the same.
//! - **One token file per Oura application and user.** Tokens belong to one
//!   client ID; programs sharing a file must use the same application, and
//!   should go through [`FileTokenStore`] so that its lock keeps them from
//!   refreshing at the same time.

mod app;
mod file_store;
mod pkce;
mod redirect;
mod refreshing;
mod scope;
mod store;
mod token_set;

pub use crate::auth::{ClientSecret, RefreshToken};
pub use app::App;
pub use file_store::FileTokenStore;
pub use pkce::{AuthorizationRequest, PkceVerifier};
pub use redirect::parse_redirect;
pub use refreshing::RefreshingTokenSource;
pub use scope::Scope;
pub use store::{MemoryTokenStore, StoreLock, TokenStore};
pub use token_set::TokenSet;

#[cfg(test)]
mod send_sync {
    use super::*;

    fn assert_send<T: Send>(_: &T) {}
    fn assert_send_sync<T: Send + Sync + 'static>() {}

    #[test]
    fn public_types_are_send_and_sync() {
        assert_send_sync::<App>();
        assert_send_sync::<TokenSet>();
        assert_send_sync::<AuthorizationRequest>();
        assert_send_sync::<MemoryTokenStore>();
        assert_send_sync::<FileTokenStore>();
        assert_send_sync::<RefreshingTokenSource<FileTokenStore>>();
        assert_send::<StoreLock>(&StoreLock::none());
    }

    #[test]
    fn request_futures_are_send() {
        // Only constructed, never polled.
        let app = App::new("id", ClientSecret::new("secret"), "http://localhost/cb");
        let verifier = PkceVerifier::new("v".repeat(43)).unwrap();
        assert_send(&app.exchange_code("code", &verifier));
        assert_send(&app.refresh(&RefreshToken::new("r")));
        assert_send(&app.revoke(&crate::AccessToken::new("a")));
        let store = FileTokenStore::new("/nonexistent/tokens.json");
        assert_send(&store.load());
        assert_send(&store.lock());
    }
}

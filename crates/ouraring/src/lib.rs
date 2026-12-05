//! Typed async client for the [Oura Ring API v2](https://cloud.ouraring.com/v2/docs).
//!
//! This is an unofficial project and is not affiliated with Oura Health Oy.
//!
//! # Example
//!
//! List a week of daily sleep scores from Oura's sandbox, which serves fake
//! data and needs no token:
//!
//! ```no_run
//! use jiff::civil::date;
//!
//! # async fn run() -> ouraring::Result<()> {
//! let client = ouraring::Client::sandbox();
//! let mut days = client
//!     .daily_sleep()
//!     .list(date(2026, 11, 1)..=date(2026, 11, 7));
//! while let Some(day) = days.next().await? {
//!     println!("{} {:?}", day.day, day.score);
//! }
//! # Ok(()) }
//! ```
//!
//! For real data, build a client with an OAuth2 access token or your own
//! [`TokenSource`]:
//!
//! ```no_run
//! let client = ouraring::Client::builder()
//!     .access_token("my-oauth-access-token")
//!     .user_agent("my-app/1.0")
//!     .build()?;
//! # Ok::<(), ouraring::Error>(())
//! ```
//!
//! # Overview
//!
//! - [`Client`] issues requests. Endpoint methods return cheap handles:
//!   [`Collection`] for date collections (list by date, get by ID),
//!   [`Series`] for datetime series (list by time range, split into 30-day
//!   windows), and [`Raw`] for untyped JSON access to any path.
//! - Lists are [`Pages`]: fetched lazily, following Oura's `next_token`.
//! - Every failure is an [`Error`] whose message says what to do. HTTP 401
//!   gives the [`TokenSource`] one chance to renew the token; HTTP 429 is
//!   retried according to the [`RetryPolicy`].
//! - Response types in [`models`] keep unknown fields and enum values instead
//!   of failing on them.
//! - [`oauth`] runs the OAuth2 login, stores the tokens and refreshes them
//!   ([`oauth::RefreshingTokenSource`]).
//!
//! Requests need a Tokio runtime.

mod auth;
mod client;
mod endpoint;
mod error;
mod http;
pub mod models;
pub mod oauth;
mod offset_datetime;
mod pages;
mod range;
mod retry;

pub use auth::{AccessToken, StaticToken, TokenSource};
pub use client::{Client, ClientBuilder};
pub use endpoint::{Collection, Document, Raw, Sample, Series};
pub use error::{Error, Result, ValidationIssue};
pub use offset_datetime::{OffsetDateTime, ParseOffsetDateTimeError};
pub use pages::{Page, Pages};
pub use range::{DateRange, DateTimeRange};
pub use retry::RetryPolicy;

/// The `jiff` crate, re-exported because its date and time types appear in
/// this crate's API.
pub use jiff;

#[cfg(test)]
mod send_sync {
    use super::*;
    use crate::models::{DailySleep, HeartRate};

    fn assert_send<T: Send>(_: &T) {}
    fn assert_send_sync<T: Send + Sync + 'static>() {}

    #[test]
    fn public_handles_are_send_and_sync() {
        assert_send_sync::<Client>();
        assert_send_sync::<Collection<DailySleep>>();
        assert_send_sync::<Series<HeartRate>>();
        assert_send_sync::<Raw>();
        assert_send_sync::<Pages<DailySleep>>();
        assert_send_sync::<Error>();
    }

    #[test]
    fn request_futures_are_send() {
        // Only constructed, never polled: this checks the types, not the network.
        let client = Client::sandbox();
        let sleep = client.daily_sleep();
        assert_send(&sleep.get("id"));
        let mut pages = sleep.list(..);
        assert_send(&pages.next_page());
        assert_send(&pages.next());
        assert_send(&client.heartrate().latest());
        assert_send(&client.raw().get("/v2", &[]));
        assert_send(&sleep.list(..).all());
    }
}

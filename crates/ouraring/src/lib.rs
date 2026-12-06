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
//! // The documents of 1 to 7 November, both included (see "Date ranges").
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
//!   windows), [`Listing`] for collections listed without a range (list,
//!   get by ID), and [`Raw`] for untyped JSON access to any path (or decoded
//!   into your own type).
//! - Lists are [`Pages`]: fetched lazily, following Oura's `next_token`.
//! - Every failure is an [`Error`] whose message says what to do. HTTP 401
//!   gives the [`TokenSource`] one chance to renew the token, except when
//!   Oura says the token lacks a scope ([`Error::InsufficientScope`]);
//!   HTTP 429 is retried according to the [`RetryPolicy`].
//! - Response types in [`models`] keep unknown fields and enum values instead
//!   of failing on them.
//! - [`oauth`] runs the OAuth2 login, stores the tokens and refreshes them
//!   ([`oauth::RefreshingTokenSource`]).
//! - [`webhook`] manages webhook subscriptions with the application's
//!   client credentials ([`webhook::Admin`]), so Oura notifies you of new
//!   data instead of being polled.
//!
//! # Requirements
//!
//! This crate requires a Tokio 1.x runtime with IO and time enabled
//! (`#[tokio::main]`, or a runtime built with `enable_all`). Polling a request
//! future outside such a runtime panics: with no runtime ("there is no reactor
//! running"), or with a runtime that lacks the IO or the time driver. OAuth
//! and webhook requests, [`oauth::FileTokenStore`] and
//! [`oauth::RefreshingTokenSource`] also panic outside a Tokio runtime; see
//! their `# Panics` sections. Building a [`Client`] needs no runtime.
//!
//! # Features
//!
//! - `rustls` (default): HTTPS through rustls, with the aws-lc-rs crypto
//!   provider and the platform's certificate verifier.
//!
//! The crate also builds with no TLS feature (`default-features = false`),
//! so that other TLS backends can be added as features later without
//! breaking such builds. Without one, clients, [`oauth::App`] and
//! [`webhook::Admin`] still build, and plain-`http` URLs (a local proxy, a
//! mock server in tests) work. Every request to an `https` URL, which
//! includes all of Oura's endpoints, fails with [`Error::Transport`]
//! before any connection is made; its source chain ends in reqwest's
//! "invalid URL, scheme is not http".
//!
//! # Date ranges
//!
//! Ranges mean exactly what Rust ranges mean. [`Collection::list`] takes a
//! range of days and returns the documents whose day is in it: `a..=b`
//! includes day `b`, `a..b` does not. Oura's `start_date` / `end_date` do not
//! mean the same on every endpoint (see [`DateRange`]), so the request covers
//! one more day on each side and the rest is filtered out. [`Series::list`]
//! takes a range of instants, split into 30-day windows, and yields each
//! sample in it once. [`Raw`] sends dates unchanged.
//!
//! Both kinds of range are closed: `a..b` or `a..=b`. An open range (`..`,
//! `a..`, `..=b`) does not compile, because Oura fills a missing bound with
//! a default of its own ("today", or the day before the other bound), which
//! is not what the Rust range means. Compute the bound you mean, for
//! instance from a `today` in the user's time zone.
//!
//! # Stability
//!
//! This crate follows [Semantic Versioning](https://semver.org) for its own
//! API: [`Client`], [`ClientBuilder`] and the handles ([`Collection`],
//! [`Series`], [`Listing`], [`Raw`], [`Pages`]), the ranges ([`DateRange`],
//! [`DateTimeRange`]), [`Error`] and the types it carries, [`TokenSource`],
//! [`RetryPolicy`], [`OffsetDateTime`], [`ENDPOINTS`] (which grows when an
//! endpoint is added), the [`oauth`] module, and [`webhook::Admin`] with its
//! request types. Before 1.0, a 0.x minor release may break them, as Cargo
//! allows; every break is listed in the CHANGELOG with migration notes.
//! Error messages (`Display`) are not part of the API: branch on variants
//! and fields.
//!
//! There is one exception, and it is part of the promise. The response
//! models ([`models`], [`webhook::Subscription`]) mirror Oura's API, which
//! this crate does not control and whose published spec has disagreed with
//! real responses before. When Oura's API changes, or real data shows that
//! a model disagrees with it (a required field that can be null or absent,
//! an integer field that holds fractions, a value of a new shape), the model
//! is corrected in a minor release, even where that changes a field's type
//! (`T` to `Option<T>`, `i64` to `f64`). The alternative would be an
//! [`Error::Decode`] that no user of this crate can fix. Such changes are
//! listed under a "Model corrections" heading in the CHANGELOG. New fields
//! and enum variants are not breaking at all: models are
//! `#[non_exhaustive]`, and their enums have an `Unknown` variant.
//!
//! Until a correction is released, the escape hatches are
//! [`extra()`](models::DailySleep::extra) (fields a model does not know),
//! the `Unknown` variant of each enum (values it does not know), and
//! [`Client::raw`] (any response as JSON).
//!
//! What the models have been checked against: Oura's OpenAPI spec 1.43, its
//! sandbox, and on 2026-12-06 one real account (one ring generation, about a
//! year of data), where every document of every endpoint decoded, with no
//! unknown field or enum value beyond the `producer_timestamp` described on
//! [`HeartRate`](models::HeartRate) and
//! [`RingBatteryLevel`](models::RingBatteryLevel). That account had no
//! `rest_mode_period` and no `session` documents, so
//! [`RestModePeriod`](models::RestModePeriod) and
//! [`Session`](models::Session) are checked against the spec and the
//! sandbox only. Other accounts, rings or features may send what that
//! account did not.
//!
//! Webhooks ([`webhook`]) are implemented from Oura's spec 1.43 and have
//! never been called against the production API: the requests, the status
//! codes and [`webhook::Subscription`] are unverified. Corrections follow
//! the model-correction policy above.
//!
//! # Known limitations
//!
//! - **Models.** A response that disagrees with a model fails with
//!   [`Error::Decode`]; see [Stability](#stability) for what the models were
//!   checked against and how corrections are released.
//! - **Scopes.** Spec 1.43 lists no scope for `daily_resilience`,
//!   `ring_configuration` and `ring_battery_level`; production requires
//!   [`oauth::Scope::Stress`] and [`oauth::Scope::RingConfiguration`], which
//!   [`oauth::Scope::ALL`] includes.
//! - **Sandbox.** Oura's sandbox answers every get-by-ID with HTTP 500 and has
//!   no `personal_info`.
//!
//! # Endpoints
//!
//! Every endpoint under `/v2/usercollection` of Oura's API (spec 1.43) has a
//! typed method; [`ENDPOINTS`] lists them for tools that work by name.
//!
//! | `Client` method | Path | Handle | Model |
//! |---|---|---|---|
//! | [`daily_activity`](Client::daily_activity) | `daily_activity` | [`Collection`] | [`DailyActivity`](models::DailyActivity) |
//! | [`daily_cardiovascular_age`](Client::daily_cardiovascular_age) | `daily_cardiovascular_age` | [`Collection`] | [`DailyCardiovascularAge`](models::DailyCardiovascularAge) |
//! | [`daily_readiness`](Client::daily_readiness) | `daily_readiness` | [`Collection`] | [`DailyReadiness`](models::DailyReadiness) |
//! | [`daily_resilience`](Client::daily_resilience) | `daily_resilience` | [`Collection`] | [`DailyResilience`](models::DailyResilience) |
//! | [`daily_sleep`](Client::daily_sleep) | `daily_sleep` | [`Collection`] | [`DailySleep`](models::DailySleep) |
//! | [`daily_spo2`](Client::daily_spo2) | `daily_spo2` | [`Collection`] | [`DailySpo2`](models::DailySpo2) |
//! | [`daily_stress`](Client::daily_stress) | `daily_stress` | [`Collection`] | [`DailyStress`](models::DailyStress) |
//! | [`enhanced_tag`](Client::enhanced_tag) | `enhanced_tag` | [`Collection`] | [`EnhancedTag`](models::EnhancedTag) |
//! | [`heartrate`](Client::heartrate) | `heartrate` | [`Series`] | [`HeartRate`](models::HeartRate) |
//! | [`personal_info`](Client::personal_info) | `personal_info` | (fetched directly) | [`PersonalInfo`](models::PersonalInfo) |
//! | [`rest_mode_period`](Client::rest_mode_period) | `rest_mode_period` | [`Collection`] | [`RestModePeriod`](models::RestModePeriod) |
//! | [`ring_battery_level`](Client::ring_battery_level) | `ring_battery_level` | [`Series`] | [`RingBatteryLevel`](models::RingBatteryLevel) |
//! | [`ring_configuration`](Client::ring_configuration) | `ring_configuration` | [`Listing`] | [`RingConfiguration`](models::RingConfiguration) |
//! | [`session`](Client::session) | `session` | [`Collection`] | [`Session`](models::Session) |
//! | [`sleep`](Client::sleep) | `sleep` | [`Collection`] | [`Sleep`](models::Sleep) |
//! | [`sleep_time`](Client::sleep_time) | `sleep_time` | [`Collection`] | [`SleepTime`](models::SleepTime) |
//! | [`tag`](Client::tag) | `tag` | [`Collection`] | [`Tag`](models::Tag) |
//! | [`vo2_max`](Client::vo2_max) | `vO2_max` | [`Collection`] | [`Vo2Max`](models::Vo2Max) |
//! | [`workout`](Client::workout) | `workout` | [`Collection`] | [`Workout`](models::Workout) |
//!
//! Webhook subscriptions (`/v2/webhook/subscription`) are managed by
//! [`webhook::Admin`].

mod auth;
mod client;
mod decode_reason;
mod endpoint;
mod error;
mod http;
pub mod models;
pub mod oauth;
mod offset_datetime;
mod pages;
mod range;
mod retry;
mod unknown;
pub mod webhook;

pub use auth::{AccessToken, ClientSecret, StaticToken, TokenSource};
pub use client::{Client, ClientBuilder};
pub use decode_reason::{DecodeReason, JsonKind};
pub use endpoint::{
    Collection, Document, ENDPOINTS, EndpointInfo, EndpointKind, Listing, Raw, Record, Sample,
    Series,
};
pub use error::{CredentialKind, Error, OAuthErrorCode, ReauthReason, Result, ValidationIssue};
pub use offset_datetime::{OffsetDateTime, ParseOffsetDateTimeError};
pub use pages::{Page, Pages};
pub use range::{DateRange, DateTimeRange};
pub use retry::RetryPolicy;
pub use unknown::UnknownValue;

/// The `jiff` crate, re-exported because its date and time types appear in
/// this crate's API.
pub use jiff;

// Compiles the README's code blocks as doctests, so the crates.io page cannot
// drift from the API.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

#[cfg(test)]
mod send_sync {
    use super::*;
    use crate::models::{DailySleep, HeartRate, RingConfiguration};

    fn assert_send<T: Send>(_: &T) {}
    fn assert_send_sync<T: Send + Sync + 'static>() {}

    #[test]
    fn public_handles_are_send_and_sync() {
        assert_send_sync::<Client>();
        assert_send_sync::<Collection<DailySleep>>();
        assert_send_sync::<Series<HeartRate>>();
        assert_send_sync::<Listing<RingConfiguration>>();
        assert_send_sync::<Raw>();
        assert_send_sync::<Pages<DailySleep>>();
        assert_send_sync::<Error>();
        assert_send_sync::<webhook::Admin>();
    }

    #[test]
    fn request_futures_are_send() {
        // Only constructed, never polled: this checks the types, not the network.
        let client = Client::sandbox();
        let sleep = client.daily_sleep();
        assert_send(&sleep.get("id"));
        let week = jiff::civil::date(2026, 11, 1)..=jiff::civil::date(2026, 11, 7);
        let mut pages = sleep.list(week.clone());
        assert_send(&pages.next_page());
        assert_send(&pages.next());
        assert_send(&client.heartrate().latest());
        assert_send(&client.raw().get("/v2", &[]));
        assert_send(&client.raw().get_as::<serde_json::Value>("/v2", &[]));
        assert_send(&sleep.list(week).all());
        assert_send(&client.ring_configuration().get("id"));
        assert_send(&client.ring_configuration().list().all());
        assert_send(&client.personal_info());
        let admin = webhook::Admin::new("id", ClientSecret::new("secret"));
        assert_send(&admin.list());
        assert_send(&admin.delete("id"));
    }
}

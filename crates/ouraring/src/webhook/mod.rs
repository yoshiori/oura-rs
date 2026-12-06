//! Webhook subscriptions: Oura calls your server when data changes.
//!
//! Oura recommends webhooks over polling. A subscription asks Oura to send
//! one kind of change ([`Operation`]) of one [`DataType`] to a callback URL;
//! subscribe once per combination. Subscriptions belong to the OAuth
//! application, not to a user, so [`Admin`] authenticates with the
//! application's client ID and secret (`x-client-id` / `x-client-secret`
//! headers), never with a user's access token.
//!
//! ```no_run
//! use ouraring::ClientSecret;
//! use ouraring::webhook::{Admin, CreateSubscription, DataType, Operation};
//!
//! # async fn run() -> ouraring::Result<()> {
//! let admin = Admin::new("my-client-id", ClientSecret::new("my-client-secret"))
//!     .with_user_agent("my-app/1.0");
//! let subscription = admin
//!     .create(&CreateSubscription::new(
//!         "https://example.com/oura-webhook",
//!         "a-long-random-verification-token",
//!         Operation::Update,
//!         DataType::DailySleep,
//!     ))
//!     .await?;
//! println!("{} expires at {}", subscription.id, subscription.expiration_time);
//!
//! // Later, before it expires:
//! admin.renew(&subscription.id).await?;
//! # Ok(()) }
//! ```
//!
//! # What has been verified
//!
//! This module is implemented from Oura's spec 1.43 and has never been
//! called against the production API: the requests, the status codes and
//! [`Subscription`] are unverified. Corrections follow the model-correction
//! policy of the crate's [Stability](crate#stability) section.
//!
//! No subscription has been created yet (that needs a public HTTPS callback).
//! The one production observation (2026-12-05, a request without
//! credentials, not through this crate): HTTP 401 with a `{"detail"}` body.
//! Taken from Oura's spec 1.43 only, not yet observed:
//!
//! - the status codes of each call (201 for create, 204 for delete, the
//!   others 200) and the response shapes, [`Subscription`] included;
//! - HTTP 403 (not 404) for an unknown subscription ID;
//! - the format of [`Subscription::expiration_time`]: the spec says only
//!   `date-time`, so a value without a UTC offset is accepted and taken as
//!   UTC;
//! - everything under "Receiving events" below.
//!
//! # Receiving events
//!
//! This crate does not run a web server. What follows is what Oura's API
//! documentation (spec 1.43, "Webhook Subscription Routes") says the
//! callback URL has to do.
//!
//! 1. **Verification.** When a subscription is created, Oura sends
//!    `GET <callback_url>?verification_token=<token>&challenge=<string>`.
//!    Answer `{"challenge": "<string>"}` if the token is the one you passed
//!    to [`CreateSubscription::new`], otherwise HTTP 401;
//!    [`challenge_response`] builds that answer.
//! 2. **Events.** Oura then sends `POST <callback_url>` about 30 seconds
//!    after a ring syncs, with a JSON body such as
//!    `{"event_type": "update", "data_type": "sleep", "object_id": "12345abc",
//!    "event_time": "2023-01-01T08:00:00+00:00", "user_id": "user123"}`.
//!    Answer with a 2xx within 10 seconds and fetch the document by
//!    `object_id` afterwards (for example with
//!    [`Collection::get`](crate::Collection::get)). Failed deliveries are
//!    retried about 10 times over roughly an hour; answering HTTP 410 cancels
//!    the subscription.
//! 3. **Signatures.** Each event carries `x-oura-signature` and
//!    `x-oura-timestamp` headers. The documentation's example computes
//!    HMAC-SHA256 with the client secret over the timestamp followed by
//!    `JSON.stringify` of the *parsed* body, upper-case hex, and compares it
//!    with the signature.
//!
//! The event body and the signature are only shown by example: the spec has
//! no schema for the body, and re-serializing parsed JSON does not say which
//! bytes are signed. This crate therefore provides no event type and no
//! signature check; deserialize the body into a type of your own.
//!
//! # Errors
//!
//! Errors map as for [`Client`](crate::Client): missing or wrong credentials
//! are [`Error::Unauthorized`](crate::Error::Unauthorized), and an unknown
//! subscription ID is [`Error::Forbidden`](crate::Error::Forbidden) (HTTP
//! 403, as Oura's spec documents). Both carry
//! [`CredentialKind::ClientCredentials`](crate::CredentialKind::ClientCredentials),
//! so their messages give webhook advice only. HTTP 429 is returned as
//! [`Error::RateLimited`](crate::Error::RateLimited) without retrying.

mod admin;
mod model;
mod verification;

pub use admin::Admin;
pub use model::{CreateSubscription, DataType, Operation, Subscription, UpdateSubscription};
pub use verification::challenge_response;

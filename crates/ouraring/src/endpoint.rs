use std::fmt;
use std::marker::PhantomData;
use std::ops::RangeBounds as _;

use jiff::civil::Date;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::{Client, DateRange, DateTimeRange, Error, Pages, Result};

pub(crate) mod sealed {
    /// Keeps [`Document`](super::Document) and [`Sample`](super::Sample)
    /// implementable only inside this crate, so items can be added to them
    /// without a breaking change.
    pub trait Sealed {}
}

/// A model served by a date collection: listed by date range and fetched by
/// document ID. Implemented by this crate's models only.
pub trait Document: sealed::Sealed + DeserializeOwned + Send + 'static {
    /// The collection name in the URL, such as `daily_sleep`.
    const PATH: &'static str;

    /// The JSON field that holds the document's day: `day`, or `start_day`
    /// for [`EnhancedTag`](crate::models::EnhancedTag) and
    /// [`RestModePeriod`](crate::models::RestModePeriod). The same as
    /// [`EndpointInfo::day_field`].
    const DAY_FIELD: &'static str;

    /// The day the document belongs to (the value of
    /// [`DAY_FIELD`](Self::DAY_FIELD)), which
    /// [`Collection::list`] filters on.
    fn day(&self) -> Date;
}

/// A model served by a datetime series such as heart rate: listed by time
/// range, at most 30 days per request. Implemented by this crate's models only.
pub trait Sample: sealed::Sealed + DeserializeOwned + Send + 'static {
    /// The collection name in the URL, such as `heartrate`.
    const PATH: &'static str;

    /// The instant of the sample (its `timestamp`), which [`Series::list`]
    /// filters on.
    fn timestamp(&self) -> jiff::Timestamp;
}

/// A model served by a listing such as ring configuration: listed without a
/// date or time range, and fetched by document ID. Implemented by this
/// crate's models only.
pub trait Record: sealed::Sealed + DeserializeOwned + Send + 'static {
    /// The collection name in the URL, such as `ring_configuration`.
    const PATH: &'static str;
}

/// How an endpoint is queried, which decides the [`Client`] handle it gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EndpointKind {
    /// Listed by date range and fetched by ID: a [`Collection`].
    Collection,
    /// Listed by datetime range in 30-day windows: a [`Series`].
    Series,
    /// Listed without a range and fetched by ID: a [`Listing`].
    Listing,
    /// A single object, not a list, such as [`Client::personal_info`].
    Single,
}

/// One endpoint under `/v2/usercollection`, as listed in [`ENDPOINTS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct EndpointInfo {
    /// The path segment after `/v2/usercollection/`, spelled as Oura spells
    /// it (`vO2_max`). The [`Client`] method has the same name in lower case
    /// ([`Client::vo2_max`]).
    pub name: &'static str,
    /// How the endpoint is queried.
    pub kind: EndpointKind,
    /// For a [`Collection`](EndpointKind::Collection), the JSON field that
    /// holds a document's day ([`Document::DAY_FIELD`]): `day`, or
    /// `start_day` for `enhanced_tag` and `rest_mode_period`. `None` for the
    /// other kinds.
    ///
    /// Oura's `start_date` / `end_date` do not select documents by this day
    /// on every endpoint (see [`DateRange`]); a tool that lists a collection
    /// through [`Raw`] can filter on this field the way
    /// [`Collection::list`] does.
    pub day_field: Option<&'static str>,
}

const fn endpoint(name: &'static str, kind: EndpointKind) -> EndpointInfo {
    let day_field = match kind {
        EndpointKind::Collection => Some(DAY),
        _ => None,
    };
    EndpointInfo {
        name,
        kind,
        day_field,
    }
}

const fn collection_with_day(name: &'static str, day_field: &'static str) -> EndpointInfo {
    EndpointInfo {
        name,
        kind: EndpointKind::Collection,
        day_field: Some(day_field),
    }
}

const DAY: &str = "day";
const START_DAY: &str = "start_day";

/// Every endpoint under `/v2/usercollection` that this crate has a typed
/// [`Client`] method for, in alphabetical order of the path.
///
/// Meant for tools that work on endpoints by name, such as a CLI.
pub const ENDPOINTS: &[EndpointInfo] = &[
    endpoint("daily_activity", EndpointKind::Collection),
    endpoint("daily_cardiovascular_age", EndpointKind::Collection),
    endpoint("daily_readiness", EndpointKind::Collection),
    endpoint("daily_resilience", EndpointKind::Collection),
    endpoint("daily_sleep", EndpointKind::Collection),
    endpoint("daily_spo2", EndpointKind::Collection),
    endpoint("daily_stress", EndpointKind::Collection),
    collection_with_day("enhanced_tag", START_DAY),
    endpoint("heartrate", EndpointKind::Series),
    endpoint("personal_info", EndpointKind::Single),
    collection_with_day("rest_mode_period", START_DAY),
    endpoint("ring_battery_level", EndpointKind::Series),
    endpoint("ring_configuration", EndpointKind::Listing),
    endpoint("session", EndpointKind::Collection),
    endpoint("sleep", EndpointKind::Collection),
    endpoint("sleep_time", EndpointKind::Collection),
    endpoint("tag", EndpointKind::Collection),
    endpoint("vO2_max", EndpointKind::Collection),
    endpoint("workout", EndpointKind::Collection),
];

/// A date collection such as daily sleep. Get one from a [`Client`] method
/// such as [`Client::daily_sleep`].
#[must_use = "a handle does nothing until one of its methods is called"]
pub struct Collection<T> {
    client: Client,
    // `fn() -> T` keeps the handle `Send + Sync` whatever `T` is.
    _model: PhantomData<fn() -> T>,
}

impl<T> Collection<T> {
    pub(crate) fn new(client: Client) -> Self {
        Self {
            client,
            _model: PhantomData,
        }
    }
}

impl<T: Document> Collection<T> {
    /// Lists the documents whose day ([`Document::day`]) is in `range`, with
    /// Rust's range semantics: `a..=b` includes day `b`, `a..b` does not.
    ///
    /// Oura's `start_date` / `end_date` do not mean that on every endpoint
    /// (see [`DateRange`]), so the request covers one more day on each
    /// side and the documents outside `range` are dropped; a page may
    /// therefore be empty although more follow. Both ends are required: an
    /// open range such as `..` or `a..` does not compile. An empty range
    /// (`b..=a` with `a < b`) sends no request and yields nothing.
    ///
    /// The first call on the returned [`Pages`] fails with
    /// [`Error::InvalidArgument`], without a request, if a bound is
    /// [`Date::MIN`] or [`Date::MAX`], since the day beyond it cannot be
    /// requested.
    ///
    /// ```no_run
    /// use ouraring::{Client, jiff::ToSpan as _, jiff::civil::date};
    ///
    /// # async fn run() -> Result<(), Box<dyn std::error::Error>> {
    /// let client = Client::sandbox();
    /// // 1 to 7 November, both included.
    /// let week = client
    ///     .daily_sleep()
    ///     .list(date(2026, 11, 1)..=date(2026, 11, 7))
    ///     .all()
    ///     .await?;
    /// // The last 30 days, today included; the caller decides what "today"
    /// // is (e.g. `jiff::Zoned::now().date()` in the user's time zone).
    /// let today = date(2026, 12, 6);
    /// let mut recent = client
    ///     .daily_activity()
    ///     .list(today.checked_sub(29.days())?..=today);
    /// while let Some(day) = recent.next().await? {
    ///     println!("{}: {:?} steps", day.day, day.steps);
    /// }
    /// # let _ = week;
    /// # Ok(()) }
    /// ```
    pub fn list(&self, range: impl Into<DateRange>) -> Pages<T> {
        let range = range.into();
        let path = self.client.typed_path(T::PATH);
        match range.widened_query() {
            Ok(Some(query)) => Pages::new(self.client.clone(), path, vec![query])
                .filtered(move |document: &T| range.contains(&document.day())),
            Ok(None) => Pages::new(self.client.clone(), path, Vec::new()),
            Err(error) => Pages::failed(self.client.clone(), error),
        }
    }

    /// Fetches one document by its ID.
    ///
    /// # Errors
    ///
    /// Any [error of a request](Error#errors-of-a-request) ([`Error::NotFound`]
    /// for an unknown ID), and [`Error::InvalidArgument`], without sending a
    /// request, if `id` contains characters other than ASCII letters, digits,
    /// `-`, `_`, `.` and `~`.
    pub async fn get(&self, id: &str) -> Result<T> {
        get_by_id(&self.client, T::PATH, id).await
    }
}

/// A collection listed without a range, such as ring configuration. Get one
/// from a [`Client`] method such as [`Client::ring_configuration`].
#[must_use = "a handle does nothing until one of its methods is called"]
pub struct Listing<T> {
    client: Client,
    _model: PhantomData<fn() -> T>,
}

impl<T> Listing<T> {
    pub(crate) fn new(client: Client) -> Self {
        Self {
            client,
            _model: PhantomData,
        }
    }
}

impl<T: Record> Listing<T> {
    /// Lists every document, following `next_token`.
    pub fn list(&self) -> Pages<T> {
        Pages::new(
            self.client.clone(),
            self.client.typed_path(T::PATH),
            vec![Vec::new()],
        )
    }

    /// Fetches one document by its ID.
    ///
    /// # Errors
    ///
    /// Any [error of a request](Error#errors-of-a-request) ([`Error::NotFound`]
    /// for an unknown ID), and [`Error::InvalidArgument`], without sending a
    /// request, if `id` contains characters other than ASCII letters, digits,
    /// `-`, `_`, `.` and `~`.
    pub async fn get(&self, id: &str) -> Result<T> {
        get_by_id(&self.client, T::PATH, id).await
    }
}

async fn get_by_id<T: DeserializeOwned>(client: &Client, collection: &str, id: &str) -> Result<T> {
    validate_document_id(id)?;
    let path = format!("{}/{}", client.typed_path(collection), id);
    client.get_json(&path, &[]).await
}

/// A datetime series such as heart rate. Get one from a [`Client`] method
/// such as [`Client::heartrate`].
#[must_use = "a handle does nothing until one of its methods is called"]
pub struct Series<T> {
    client: Client,
    _model: PhantomData<fn() -> T>,
}

impl<T> Series<T> {
    pub(crate) fn new(client: Client) -> Self {
        Self {
            client,
            _model: PhantomData,
        }
    }
}

#[derive(Deserialize)]
struct LatestResponse<T> {
    data: Vec<T>,
}

impl<T: Sample> Series<T> {
    /// Lists the samples whose instant is in `range`: `start..end` leaves
    /// out `end`, `start..=end` includes it.
    ///
    /// The range is split into consecutive windows of at most 30 days
    /// ([`DateTimeRange::windows`]), which are requested in order. Oura
    /// includes both bounds of a request, so the sample on an instant two
    /// windows share comes back twice; each window keeps only the samples of
    /// its own part of the range, so every sample is yielded once. A page
    /// can therefore be empty while more follow (see [`Pages`]). Oura also
    /// paginates long windows of `heartrate`; the pager follows them. An
    /// empty or inverted range sends no request and yields nothing.
    ///
    /// ```no_run
    /// use ouraring::Client;
    /// use ouraring::jiff::Timestamp;
    ///
    /// # async fn run() -> Result<(), Box<dyn std::error::Error>> {
    /// let client = Client::sandbox();
    /// let start: Timestamp = "2026-11-01T00:00:00Z".parse()?;
    /// let end: Timestamp = "2026-12-01T00:00:00Z".parse()?;
    /// // November; a sample at `end` is left out.
    /// let mut samples = client.heartrate().list(start..end);
    /// while let Some(sample) = samples.next().await? {
    ///     println!("{} {} bpm", sample.timestamp, sample.bpm);
    /// }
    /// // `start..=end` includes a sample at `end`.
    /// let battery = client.ring_battery_level().list(start..=end).all().await?;
    /// # let _ = battery;
    /// # Ok(()) }
    /// ```
    pub fn list(&self, range: impl Into<DateTimeRange>) -> Pages<T> {
        let windows: Vec<DateTimeRange> = range.into().windows().collect();
        let queries = windows.iter().map(DateTimeRange::query).collect();
        Pages::new(
            self.client.clone(),
            self.client.typed_path(T::PATH),
            queries,
        )
        .filtered_by_window(move |sample: &T, window| windows[window].contains(&sample.timestamp()))
    }

    /// Fetches the most recent sample (`latest=true`), if there is one.
    ///
    /// # Errors
    ///
    /// Any [error of a request](Error#errors-of-a-request).
    pub async fn latest(&self) -> Result<Option<T>> {
        let query = [("latest".to_owned(), "true".to_owned())];
        let response: LatestResponse<T> = self
            .client
            .get_json(&self.client.typed_path(T::PATH), &query)
            .await?;
        Ok(response.data.into_iter().next())
    }
}

/// Untyped access to any endpoint. Get one from [`Client::raw`].
///
/// Paths are sent verbatim after the base URL: sandbox mode does **not**
/// rewrite them, so pass `/v2/sandbox/usercollection/...` yourself when
/// talking to the sandbox.
#[derive(Clone)]
#[must_use = "a handle does nothing until one of its methods is called"]
pub struct Raw {
    client: Client,
}

impl Raw {
    pub(crate) fn new(client: Client) -> Self {
        Self { client }
    }

    /// Sends `GET path?query` and returns the JSON body.
    ///
    /// `path` must start with `/`, such as `/v2/usercollection/personal_info`,
    /// and contain only ASCII letters, digits and `/-_.~`.
    ///
    /// # Errors
    ///
    /// Any [error of a request](Error#errors-of-a-request) (`Decode` only if
    /// the body is not JSON), and [`Error::InvalidArgument`], without sending
    /// a request, for a path that breaks the rules above.
    ///
    /// ```no_run
    /// # async fn run() -> ouraring::Result<()> {
    /// let client = ouraring::Client::sandbox();
    /// let body = client
    ///     .raw()
    ///     .get("/v2/sandbox/usercollection/daily_sleep", &[("start_date", "2026-11-01")])
    ///     .await?;
    /// println!("{body}");
    /// # Ok(()) }
    /// ```
    pub async fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<serde_json::Value> {
        self.get_as(path, query).await
    }

    /// Like [`get`](Self::get), but decodes the body into `T` instead of a
    /// [`serde_json::Value`].
    ///
    /// Use it for your own types, or to keep the body exactly as Oura sent
    /// it: `Value` stores numbers as `f64` / `i64` / `u64`, so `1.10` comes
    /// back as `1.1`, while serde_json's `RawValue` (its `raw_value`
    /// feature, which this crate does not enable) keeps the text.
    ///
    /// # Errors
    ///
    /// As for [`get`](Self::get); [`Error::Decode`](crate::Error::Decode)
    /// also when the body does not fit `T`.
    ///
    /// ```no_run
    /// # async fn run() -> ouraring::Result<()> {
    /// #[derive(serde::Deserialize)]
    /// struct Info {
    ///     age: Option<i64>,
    /// }
    ///
    /// let client = ouraring::Client::sandbox();
    /// let info: Info = client
    ///     .raw()
    ///     .get_as("/v2/usercollection/personal_info", &[])
    ///     .await?;
    /// println!("{:?}", info.age);
    /// # Ok(()) }
    /// ```
    pub async fn get_as<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T> {
        validate_raw_path(path)?;
        self.client.get_json(path, &owned_query(query)).await
    }

    /// Lists a collection, following `next_token`, yielding each element of
    /// `data`. The same path rules as [`get`](Self::get) apply; a bad path is
    /// returned by the first call on the returned [`Pages`].
    ///
    /// The query is sent verbatim and nothing is filtered, unlike
    /// [`Collection::list`]. So `start_date` / `end_date` mean whatever Oura
    /// makes of them: in production most collections include both days, but
    /// some leave out the first or the last, and the sandbox excludes the
    /// `end_date` day (see [`DateRange`]). To get the
    /// documents of some days, ask for one more day on each side and keep
    /// those whose [`EndpointInfo::day_field`] is in range.
    pub fn list(&self, path: &str, query: &[(&str, &str)]) -> Pages<serde_json::Value> {
        self.list_as(path, query)
    }

    /// Like [`list`](Self::list), but decodes each element of `data` into
    /// `T` instead of a [`serde_json::Value`] (see [`get_as`](Self::get_as)).
    pub fn list_as<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Pages<T> {
        match validate_raw_path(path) {
            Ok(()) => Pages::new(
                self.client.clone(),
                path.to_owned(),
                vec![owned_query(query)],
            ),
            Err(error) => Pages::failed(self.client.clone(), error),
        }
    }
}

fn owned_query(query: &[(&str, &str)]) -> Vec<(String, String)> {
    query
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn is_unreserved(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~')
}

/// IDs become a path segment, so they are restricted to characters that need
/// no escaping and cannot change which URL is requested.
pub(crate) fn validate_document_id(id: &str) -> Result<()> {
    if id.is_empty() || id == "." || id == ".." || !id.chars().all(is_unreserved) {
        return Err(Error::invalid_argument(
            "the document ID must be non-empty and contain only ASCII letters, digits, \
             `-`, `_`, `.` and `~`; pass an `id` from a listed document",
        ));
    }
    Ok(())
}

/// Raw paths are appended to the base URL, so anything that could change the
/// host (such as `@`) or smuggle a query is rejected.
fn validate_raw_path(path: &str) -> Result<()> {
    if !path.starts_with('/') || !path.chars().all(|c| c == '/' || is_unreserved(c)) {
        return Err(Error::invalid_argument(
            "the raw path must start with `/` and contain only ASCII letters, digits and \
             `/-_.~`, such as `/v2/usercollection/personal_info`; pass query parameters \
             separately",
        ));
    }
    Ok(())
}

impl<T> Clone for Collection<T> {
    fn clone(&self) -> Self {
        Self::new(self.client.clone())
    }
}

impl<T> Clone for Series<T> {
    fn clone(&self) -> Self {
        Self::new(self.client.clone())
    }
}

impl<T> Clone for Listing<T> {
    fn clone(&self) -> Self {
        Self::new(self.client.clone())
    }
}

impl<T> fmt::Debug for Listing<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Listing")
            .field("model", &std::any::type_name::<T>())
            .finish_non_exhaustive()
    }
}

impl<T> fmt::Debug for Collection<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Collection")
            .field("model", &std::any::type_name::<T>())
            .finish_non_exhaustive()
    }
}

impl<T> fmt::Debug for Series<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Series")
            .field("model", &std::any::type_name::<T>())
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Raw {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Raw").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `EndpointInfo::day_field` is what the typed models filter on.
    #[test]
    fn the_table_and_the_models_agree_on_the_day_field() {
        use crate::models::*;
        fn of<T: Document>() -> (&'static str, &'static str) {
            (T::PATH, T::DAY_FIELD)
        }
        let typed = [
            of::<DailyActivity>(),
            of::<DailyCardiovascularAge>(),
            of::<DailyReadiness>(),
            of::<DailyResilience>(),
            of::<DailySleep>(),
            of::<DailySpo2>(),
            of::<DailyStress>(),
            of::<EnhancedTag>(),
            of::<RestModePeriod>(),
            of::<Session>(),
            of::<Sleep>(),
            of::<SleepTime>(),
            of::<Tag>(),
            of::<Vo2Max>(),
            of::<Workout>(),
        ];
        let table: Vec<(&str, &str)> = ENDPOINTS
            .iter()
            .filter_map(|e| e.day_field.map(|field| (e.name, field)))
            .collect();
        assert_eq!(table, typed);
        assert_eq!(
            ENDPOINTS
                .iter()
                .filter(|e| e.kind == EndpointKind::Collection)
                .count(),
            typed.len()
        );
    }

    #[test]
    fn document_ids_are_allow_listed() {
        for ok in [
            "daily_sleep-1-2026-11-1",
            "8f9a5221-639e-4a85-81cb-4065ef23f979",
            "a.b~c",
        ] {
            assert!(validate_document_id(ok).is_ok(), "{ok}");
        }
        for bad in [
            "", ".", "..", "a/b", "a?b", "a#b", "a%2F", "a b", "@evil", "é",
        ] {
            assert!(validate_document_id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn raw_paths_are_allow_listed() {
        for ok in [
            "/v2/usercollection/personal_info",
            "/v2/sandbox/usercollection/vO2_max",
        ] {
            assert!(validate_raw_path(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "v2/usercollection",
            "@evil.example/v2",
            "/v2?x=1",
            "/v2#x",
            "/v2/%2e%2e",
            "/v2 x",
            "//user@evil.example/",
        ] {
            assert!(validate_raw_path(bad).is_err(), "{bad}");
        }
    }
}

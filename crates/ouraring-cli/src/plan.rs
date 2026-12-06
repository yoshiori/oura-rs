//! Turns `list`, `get` and `raw` arguments into the requests to send. Pure:
//! "today" and the time zone are passed in.

use std::ops::{Bound, RangeBounds as _};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _};
use ouraring::{DateTimeRange, ENDPOINTS, EndpointInfo, EndpointKind};

use crate::error::CliError;
use crate::json::Json;

pub type Query = Vec<(String, String)>;

const COLLECTION_PREFIX: &str = "/v2/usercollection";
const SANDBOX_COLLECTION_PREFIX: &str = "/v2/sandbox/usercollection";
/// Accepted as `vO2_max`, which is how Oura spells the path.
const VO2_MAX_ALIAS: (&str, &str) = ("vo2_max", "vO2_max");
/// Without `--since`, a list covers this many days, the last day (`--until`,
/// default today) included.
pub const DEFAULT_LIST_DAYS: i64 = 7;
const RAW_PATH_PREFIX: &str = "/v2/";

/// Looks `name` up in the library's endpoint table.
pub fn resolve_endpoint(name: &str) -> Result<EndpointInfo, CliError> {
    let name = if name == VO2_MAX_ALIAS.0 {
        VO2_MAX_ALIAS.1
    } else {
        name
    };
    ENDPOINTS
        .iter()
        .find(|endpoint| endpoint.name == name)
        .copied()
        .ok_or_else(|| {
            let names: Vec<&str> = ENDPOINTS.iter().map(|e| e.name).collect();
            CliError::usage(format!(
                "unknown endpoint `{name}`; valid endpoints: {} (`vO2_max` may also be \
                 written `vo2_max`)",
                names.join(", ")
            ))
        })
}

fn collection_path(endpoint: &EndpointInfo, sandbox: bool) -> String {
    usercollection_path(endpoint.name, sandbox)
}

/// The path of the endpoint `name`, in the sandbox or not.
pub fn usercollection_path(name: &str, sandbox: bool) -> String {
    let prefix = if sandbox {
        SANDBOX_COLLECTION_PREFIX
    } else {
        COLLECTION_PREFIX
    };
    format!("{prefix}/{name}")
}

/// What `list` sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListPlan {
    /// List `path` once per request, in order, following `next_token`; print
    /// each element of `data` that the request keeps.
    Pages {
        path: String,
        requests: Vec<Request>,
    },
    /// Get the single object at `path` and print it.
    Single { path: String },
}

/// One listing of a [`ListPlan::Pages`]: its query, and which of the
/// returned elements belong to the output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub query: Query,
    pub keep: Keep,
}

impl Request {
    fn all(query: Query) -> Self {
        Self {
            query,
            keep: Keep::All,
        }
    }
}

/// Which listed elements are printed. Oura's bounds do not select exactly
/// the asked days on every endpoint, so a request asks for more and this
/// drops the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    All,
    /// Documents whose `field` is a day in `since..=until`. A document
    /// without the field, or with something that is not a date in it, is
    /// kept: it cannot be placed, and dropping it would hide data.
    Days {
        field: &'static str,
        since: Date,
        until: Date,
    },
    /// Samples whose `timestamp` is in this window. Oura includes both
    /// bounds of a request, so the sample on the instant two windows share
    /// comes back twice; keeping each window's own part prints it once. A
    /// sample without a parseable `timestamp` is kept.
    Window(DateTimeRange),
}

impl Keep {
    pub fn keeps(&self, item: &Json) -> bool {
        match *self {
            Self::All => true,
            Self::Days {
                field,
                since,
                until,
            } => match item
                .get(field)
                .and_then(Json::as_str)
                .and_then(|day| day.parse::<Date>().ok())
            {
                Some(day) => (since..=until).contains(&day),
                None => true,
            },
            Self::Window(window) => match item
                .get("timestamp")
                .and_then(Json::as_str)
                .and_then(|at| at.parse::<Timestamp>().ok())
            {
                Some(at) => window.contains(&at),
                None => true,
            },
        }
    }
}

/// The day range of a list: `--since` / `--until`, both inclusive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Days {
    pub since: Option<Date>,
    pub until: Option<Date>,
}

impl Days {
    fn is_empty(&self) -> bool {
        self.since.is_none() && self.until.is_none()
    }

    /// Fills in the defaults: `until` is `today`, `since` is
    /// such that `since..=until` holds [`DEFAULT_LIST_DAYS`] days.
    fn resolve(self, today: Date) -> Result<(Date, Date), CliError> {
        let until = self.until.unwrap_or(today);
        let since = match self.since {
            Some(since) => since,
            None => until
                .checked_sub((DEFAULT_LIST_DAYS - 1).days())
                .map_err(|e| CliError::usage(format!("--until {until} is too early ({e})")))?,
        };
        if since > until {
            return Err(CliError::usage(format!(
                "--since {since} is after --until {until}; pass a start day on or before the \
                 end day"
            )));
        }
        Ok((since, until))
    }
}

/// Plans `list <endpoint> [--since] [--until]`.
///
/// - Collection: `start_date` / `end_date` are one day wider than
///   `since..=until`, and the documents whose day field
///   ([`EndpointInfo::day_field`]) is outside it are dropped, since Oura's
///   bounds do not mean the same on every endpoint (see `ouraring::DateRange`).
/// - Series: the days are turned into `[start of since, start of the day
///   after until)` in `tz`, split into Oura's 30-day windows.
/// - Listing: no range; `--since` / `--until` are refused.
/// - Single (`personal_info`): one object; refused in the sandbox.
pub fn plan_list(
    endpoint: &str,
    days: Days,
    sandbox: bool,
    today: Date,
    tz: &TimeZone,
) -> Result<ListPlan, CliError> {
    let endpoint = resolve_endpoint(endpoint)?;
    let path = collection_path(&endpoint, sandbox);
    match endpoint.kind {
        EndpointKind::Collection => {
            let (since, until) = days.resolve(today)?;
            let start = since
                .yesterday()
                .map_err(|e| CliError::usage(format!("--since {since} is too early ({e})")))?;
            let end = until
                .tomorrow()
                .map_err(|e| CliError::usage(format!("--until {until} is too late ({e})")))?;
            let keep = endpoint.day_field.map_or(Keep::All, |field| Keep::Days {
                field,
                since,
                until,
            });
            Ok(ListPlan::Pages {
                path,
                requests: vec![Request {
                    query: vec![
                        ("start_date".to_owned(), start.to_string()),
                        ("end_date".to_owned(), end.to_string()),
                    ],
                    keep,
                }],
            })
        }
        EndpointKind::Series => {
            let (since, until) = days.resolve(today)?;
            let start = start_of_day(since, tz)?;
            let end = start_of_day(
                until
                    .tomorrow()
                    .map_err(|e| CliError::usage(format!("--until {until} is too late ({e})")))?,
                tz,
            )?;
            let requests = DateTimeRange::new(start, end)
                .windows()
                .map(|window| Request {
                    query: window_query(&window)
                        .into_iter()
                        .map(|(key, value)| (key.to_owned(), value))
                        .collect(),
                    keep: Keep::Window(window),
                })
                .collect();
            Ok(ListPlan::Pages { path, requests })
        }
        EndpointKind::Listing => {
            if !days.is_empty() {
                return Err(CliError::usage(format!(
                    "`{}` is listed without a date range; drop --since and --until",
                    endpoint.name
                )));
            }
            Ok(ListPlan::Pages {
                path,
                requests: vec![Request::all(Vec::new())],
            })
        }
        EndpointKind::Single => {
            if !days.is_empty() {
                return Err(CliError::usage(format!(
                    "`{}` is a single object without a date range; drop --since and --until",
                    endpoint.name
                )));
            }
            if sandbox {
                return Err(sandbox_has_no(endpoint.name));
            }
            Ok(ListPlan::Single { path })
        }
        _ => Err(unsupported_kind(endpoint.name)),
    }
}

pub fn start_of_day(day: Date, tz: &TimeZone) -> Result<Timestamp, CliError> {
    day.to_zoned_datetime(tz.clone())
        .map(|zoned| zoned.timestamp())
        .map_err(|e| CliError::usage(format!("cannot place the day {day} in time ({e})")))
}

/// The instant a window starts at, if it has a start bound (windows always
/// do; `DateTimeRange` only reads its bounds through `RangeBounds`).
pub fn window_start(window: &DateTimeRange) -> Option<Timestamp> {
    bound_instant(window.start_bound())
}

/// The instant a window ends at, included or not, if it has an end bound.
pub fn window_end(window: &DateTimeRange) -> Option<Timestamp> {
    bound_instant(window.end_bound())
}

fn bound_instant(bound: Bound<&Timestamp>) -> Option<Timestamp> {
    match bound {
        Bound::Included(t) | Bound::Excluded(t) => Some(*t),
        Bound::Unbounded => None,
    }
}

/// The `start_datetime` / `end_datetime` query of one window, as
/// `Series::list` sends it: an included end is asked for a second later, in
/// case Oura leaves out `end_datetime`.
pub fn window_query(window: &DateTimeRange) -> Vec<(&'static str, String)> {
    let mut query = Vec::new();
    if let Some(start) = window_start(window) {
        query.push(("start_datetime", start.to_string()));
    }
    let end = match window.end_bound() {
        Bound::Included(end) => Some(
            end.checked_add(jiff::SignedDuration::from_secs(1))
                .unwrap_or(*end),
        ),
        Bound::Excluded(end) => Some(*end),
        Bound::Unbounded => None,
    };
    if let Some(end) = end {
        query.push(("end_datetime", end.to_string()));
    }
    query
}

fn sandbox_has_no(name: &str) -> CliError {
    CliError::usage(format!(
        "the Oura sandbox has no `{name}`; run without --sandbox"
    ))
}

fn unsupported_kind(name: &str) -> CliError {
    CliError::other(format!(
        "this version of ouraring cannot query `{name}`; update ouraring-cli"
    ))
}

/// Plans `get <endpoint> <id>`: the path of one document.
pub fn plan_get(endpoint: &str, id: &str, sandbox: bool) -> Result<String, CliError> {
    let endpoint = resolve_endpoint(endpoint)?;
    match endpoint.kind {
        EndpointKind::Collection | EndpointKind::Listing => {
            validate_document_id(id)?;
            Ok(format!("{}/{id}", collection_path(&endpoint, sandbox)))
        }
        EndpointKind::Series => Err(CliError::usage(format!(
            "`{}` samples have no IDs; use `ouraring list {}` instead",
            endpoint.name, endpoint.name
        ))),
        EndpointKind::Single => Err(CliError::usage(format!(
            "`{}` is a single object without IDs; use `ouraring list {}` instead",
            endpoint.name, endpoint.name
        ))),
        _ => Err(unsupported_kind(endpoint.name)),
    }
}

/// The ID becomes a path segment, so only characters that need no escaping
/// and cannot change the path are allowed (the library's typed `get` applies
/// the same rule).
fn validate_document_id(id: &str) -> Result<(), CliError> {
    let unreserved = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~');
    if id.is_empty() || id == "." || id == ".." || !id.chars().all(unreserved) {
        return Err(CliError::usage(format!(
            "invalid document ID {id:?}: use only ASCII letters, digits, `-`, `_`, `.` and \
             `~`, as in the `id` of a listed document"
        )));
    }
    Ok(())
}

/// Plans `raw <path> [key=value ...]`.
pub fn plan_raw(path: &str, params: &[String]) -> Result<(String, Query), CliError> {
    if !path.starts_with(RAW_PATH_PREFIX) {
        return Err(CliError::usage(format!(
            "the raw path must start with `{RAW_PATH_PREFIX}`, such as \
             /v2/usercollection/daily_sleep"
        )));
    }
    let query = params
        .iter()
        .map(|param| match param.split_once('=') {
            Some((key, value)) if !key.is_empty() => Ok((key.to_owned(), value.to_owned())),
            _ => Err(CliError::usage(format!(
                "query parameter {param:?} is not `key=value`; write it like start_date=2026-11-01"
            ))),
        })
        .collect::<Result<Query, _>>()?;
    Ok((path.to_owned(), query))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use jiff::tz::Offset;
    use serde_json::json;

    const TODAY: Date = date(2026, 12, 5);

    fn json_of(value: serde_json::Value) -> Json {
        Json::parse(&value.to_string()).unwrap()
    }

    fn q(pairs: &[(&str, &str)]) -> Query {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn days(since: Option<Date>, until: Option<Date>) -> Days {
        Days { since, until }
    }

    fn list(endpoint: &str, d: Days, sandbox: bool) -> Result<ListPlan, CliError> {
        plan_list(endpoint, d, sandbox, TODAY, &TimeZone::UTC)
    }

    fn assert_usage<T: std::fmt::Debug>(result: Result<T, CliError>, needle: &str) {
        match result {
            Err(CliError::Usage(message)) => assert!(message.contains(needle), "{message}"),
            other => panic!("expected a usage error containing {needle:?}, got {other:?}"),
        }
    }

    #[test]
    fn every_library_endpoint_resolves_and_vo2_max_has_an_alias() {
        for endpoint in ENDPOINTS {
            assert_eq!(resolve_endpoint(endpoint.name).unwrap(), *endpoint);
        }
        assert_eq!(resolve_endpoint("vo2_max").unwrap().name, "vO2_max");
    }

    #[test]
    fn unknown_endpoints_are_refused_with_the_valid_names() {
        for bad in [
            "sleeps",
            "",
            "Daily_Sleep",
            "../personal_info",
            "daily_sleep/x",
        ] {
            let err = resolve_endpoint(bad).unwrap_err();
            assert_eq!(err.exit_code(), 2);
            let message = err.to_string();
            assert!(
                message.contains("valid endpoints: daily_activity"),
                "{message}"
            );
            assert!(message.contains("workout"), "{message}");
        }
    }

    /// The request of a collection list: one day wider than `since..=until`,
    /// keeping the documents whose `field` is in it.
    fn days_request(field: &'static str, since: Date, until: Date) -> Request {
        Request {
            query: q(&[
                ("start_date", &since.yesterday().unwrap().to_string()),
                ("end_date", &until.tomorrow().unwrap().to_string()),
            ]),
            keep: Keep::Days {
                field,
                since,
                until,
            },
        }
    }

    #[test]
    fn collection_list_asks_for_a_day_more_on_each_side() {
        let plan = list(
            "daily_sleep",
            days(Some(date(2026, 11, 1)), Some(date(2026, 11, 4))),
            false,
        );
        let ListPlan::Pages { path, requests } = plan.unwrap() else {
            panic!("not pages");
        };
        assert_eq!(path, "/v2/usercollection/daily_sleep");
        assert_eq!(
            requests,
            [Request {
                query: q(&[("start_date", "2026-10-31"), ("end_date", "2026-11-05")]),
                keep: Keep::Days {
                    field: "day",
                    since: date(2026, 11, 1),
                    until: date(2026, 11, 4),
                },
            }]
        );
    }

    #[test]
    fn collection_lists_keep_the_days_asked_for_by_the_day_field() {
        let plan = list(
            "enhanced_tag",
            days(Some(date(2026, 11, 1)), Some(date(2026, 11, 2))),
            false,
        )
        .unwrap();
        let ListPlan::Pages { requests, .. } = plan else {
            panic!("not pages");
        };
        let keep = requests[0].keep;
        assert_eq!(
            keep,
            Keep::Days {
                field: "start_day",
                since: date(2026, 11, 1),
                until: date(2026, 11, 2)
            }
        );
        assert!(!keep.keeps(&json_of(json!({"start_day": "2026-10-31"}))));
        assert!(keep.keeps(&json_of(json!({"start_day": "2026-11-01"}))));
        assert!(keep.keeps(&json_of(json!({"start_day": "2026-11-02"}))));
        assert!(!keep.keeps(&json_of(json!({"start_day": "2026-11-03"}))));
        // `day` is not this endpoint's day field.
        assert!(keep.keeps(&json_of(json!({"day": "2026-10-31"}))));
        // Documents that cannot be placed are kept.
        assert!(keep.keeps(&json_of(json!({"start_day": null}))));
        assert!(keep.keeps(&json_of(json!({"start_day": "soon"}))));
        assert!(keep.keeps(&json_of(json!({"start_day": 20261031}))));
        assert!(Keep::All.keeps(&json_of(json!({"day": "1999-01-01"}))));
    }

    #[test]
    fn collection_list_defaults_to_the_last_7_days_ending_today() {
        let plan = list("vo2_max", Days::default(), true).unwrap();
        assert_eq!(
            plan,
            ListPlan::Pages {
                path: "/v2/sandbox/usercollection/vO2_max".into(),
                // 11-29 to 12-05, both included: 7 days.
                requests: vec![days_request("day", date(2026, 11, 29), TODAY)],
            }
        );
        // Only --until: the 7 days ending with it.
        let plan = list("tag", days(None, Some(date(2026, 1, 3))), false).unwrap();
        assert_eq!(
            plan,
            ListPlan::Pages {
                path: "/v2/usercollection/tag".into(),
                requests: vec![days_request("day", date(2025, 12, 28), date(2026, 1, 3))],
            }
        );
        // Only --since: until today.
        let plan = list("tag", days(Some(date(2026, 12, 1)), None), false).unwrap();
        assert_eq!(
            plan,
            ListPlan::Pages {
                path: "/v2/usercollection/tag".into(),
                requests: vec![days_request("day", date(2026, 12, 1), TODAY)],
            }
        );
    }

    #[test]
    fn collection_days_at_the_edge_of_the_calendar_are_refused() {
        assert_usage(
            list("tag", days(Some(Date::MIN), Some(date(2026, 1, 1))), false),
            "too early",
        );
        assert_usage(
            list("tag", days(Some(date(2026, 1, 1)), Some(Date::MAX)), false),
            "too late",
        );
    }

    #[test]
    fn since_after_until_is_refused() {
        assert_usage(
            list(
                "daily_sleep",
                days(Some(date(2026, 11, 5)), Some(date(2026, 11, 4))),
                false,
            ),
            "--since 2026-11-05 is after --until 2026-11-04",
        );
        assert_usage(
            list("heartrate", days(Some(date(2026, 12, 6)), None), false),
            "is after",
        );
        // One day is fine.
        assert!(
            list(
                "daily_sleep",
                days(Some(date(2026, 11, 4)), Some(date(2026, 11, 4))),
                false
            )
            .is_ok()
        );
    }

    #[test]
    fn series_list_covers_whole_days_in_the_time_zone() {
        let tokyo = TimeZone::fixed(Offset::constant(9));
        let plan = plan_list(
            "heartrate",
            days(Some(date(2026, 11, 1)), Some(date(2026, 11, 4))),
            false,
            TODAY,
            &tokyo,
        )
        .unwrap();
        assert_eq!(
            plan,
            ListPlan::Pages {
                path: "/v2/usercollection/heartrate".into(),
                requests: vec![window_request(
                    "2026-10-31T15:00:00Z",
                    "2026-11-04T15:00:00Z"
                )],
            }
        );
    }

    fn window_request(start: &str, end: &str) -> Request {
        Request {
            query: q(&[("start_datetime", start), ("end_datetime", end)]),
            keep: Keep::Window(DateTimeRange::new(
                start.parse().unwrap(),
                end.parse().unwrap(),
            )),
        }
    }

    #[test]
    fn window_queries_send_both_bounds_and_an_included_end_a_second_late() {
        let a: Timestamp = "2026-11-01T00:00:00Z".parse().unwrap();
        let b: Timestamp = "2026-11-02T00:00:00Z".parse().unwrap();
        let half_open = DateTimeRange::from(a..b);
        assert_eq!(
            window_query(&half_open),
            [
                ("start_datetime", "2026-11-01T00:00:00Z".to_owned()),
                ("end_datetime", "2026-11-02T00:00:00Z".to_owned()),
            ]
        );
        assert_eq!(
            window_query(&DateTimeRange::from(a..=b)),
            [
                ("start_datetime", "2026-11-01T00:00:00Z".to_owned()),
                ("end_datetime", "2026-11-02T00:00:01Z".to_owned()),
            ]
        );
        assert_eq!(
            (window_start(&half_open), window_end(&half_open)),
            (Some(a), Some(b))
        );
    }

    #[test]
    fn long_series_lists_are_split_into_30_day_windows() {
        let plan = list(
            "ring_battery_level",
            days(Some(date(2026, 1, 1)), Some(date(2026, 3, 1))),
            true,
        )
        .unwrap();
        assert_eq!(
            plan,
            ListPlan::Pages {
                path: "/v2/sandbox/usercollection/ring_battery_level".into(),
                requests: vec![
                    window_request("2026-01-01T00:00:00Z", "2026-01-31T00:00:00Z"),
                    window_request("2026-01-31T00:00:00Z", "2026-03-02T00:00:00Z"),
                ],
            }
        );
    }

    #[test]
    fn a_window_keeps_its_own_samples_only() {
        let keep = window_request("2026-01-01T00:00:00Z", "2026-01-31T00:00:00Z").keep;
        assert!(keep.keeps(&json_of(json!({"timestamp": "2026-01-01T00:00:00Z"}))));
        assert!(keep.keeps(&json_of(json!({"timestamp": "2026-01-30T23:59:59+00:00"}))));
        // The next window's first instant, which Oura returns here too.
        assert!(!keep.keeps(&json_of(json!({"timestamp": "2026-01-31T00:00:00Z"}))));
        assert!(!keep.keeps(&json_of(json!({"timestamp": "2026-01-31T09:00:00+09:00"}))));
        assert!(!keep.keeps(&json_of(json!({"timestamp": "2025-12-31T23:59:59Z"}))));
        // Samples that cannot be placed are kept.
        assert!(keep.keeps(&json_of(json!({"timestamp": null}))));
        assert!(keep.keeps(&json_of(json!({"bpm": 60}))));
    }

    #[test]
    fn listing_has_no_range() {
        assert_eq!(
            list("ring_configuration", Days::default(), false).unwrap(),
            ListPlan::Pages {
                path: "/v2/usercollection/ring_configuration".into(),
                requests: vec![Request::all(Vec::new())],
            }
        );
        assert_usage(
            list("ring_configuration", days(Some(TODAY), None), false),
            "drop --since and --until",
        );
        assert_usage(
            list("ring_configuration", days(None, Some(TODAY)), false),
            "drop --since and --until",
        );
    }

    #[test]
    fn single_is_one_object_and_not_in_the_sandbox() {
        assert_eq!(
            list("personal_info", Days::default(), false).unwrap(),
            ListPlan::Single {
                path: "/v2/usercollection/personal_info".into()
            }
        );
        assert_usage(
            list("personal_info", Days::default(), true),
            "sandbox has no `personal_info`",
        );
        assert_usage(
            list("personal_info", days(Some(TODAY), None), false),
            "drop --since and --until",
        );
    }

    #[test]
    fn get_builds_the_document_path_for_collections_and_listings() {
        assert_eq!(
            plan_get("daily_sleep", "abc-1", false).unwrap(),
            "/v2/usercollection/daily_sleep/abc-1"
        );
        assert_eq!(
            plan_get("ring_configuration", "r.1~x", true).unwrap(),
            "/v2/sandbox/usercollection/ring_configuration/r.1~x"
        );
        assert_usage(plan_get("heartrate", "x", false), "have no IDs");
        assert_usage(plan_get("personal_info", "x", false), "without IDs");
        assert_usage(plan_get("nope", "x", false), "unknown endpoint");
    }

    #[test]
    fn get_refuses_ids_that_would_change_the_path() {
        for bad in [
            "",
            ".",
            "..",
            "a/b",
            "../personal_info",
            "a?b",
            "a#b",
            "%2F",
            "a b",
            "é",
        ] {
            assert_usage(plan_get("daily_sleep", bad, false), "invalid document ID");
        }
    }

    #[test]
    fn raw_takes_v2_paths_and_key_value_pairs() {
        let params = [
            "start_date=2026-11-01".to_owned(),
            "x=".to_owned(),
            "a=b=c".to_owned(),
        ];
        assert_eq!(
            plan_raw("/v2/usercollection/daily_sleep", &params).unwrap(),
            (
                "/v2/usercollection/daily_sleep".to_owned(),
                q(&[("start_date", "2026-11-01"), ("x", ""), ("a", "b=c")])
            )
        );
        for bad in [
            "v2/usercollection",
            "/v1/x",
            "/oauth/token",
            "/v2",
            "https://x/v2/",
        ] {
            assert_usage(plan_raw(bad, &[]), "must start with `/v2/`");
        }
        for bad in ["novalue", "=x"] {
            assert_usage(plan_raw("/v2/x", &[bad.to_owned()]), "is not `key=value`");
        }
    }
}

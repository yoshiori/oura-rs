//! Turns `list`, `get` and `raw` arguments into the requests to send. Pure:
//! "today" and the time zone are passed in.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _};
use ouraring::{DateTimeRange, ENDPOINTS, EndpointInfo, EndpointKind};

use crate::error::CliError;

pub type Query = Vec<(String, String)>;

const COLLECTION_PREFIX: &str = "/v2/usercollection";
const SANDBOX_COLLECTION_PREFIX: &str = "/v2/sandbox/usercollection";
/// Accepted as `vO2_max`, which is how Oura spells the path.
const VO2_MAX_ALIAS: (&str, &str) = ("vo2_max", "vO2_max");
/// Without `--since`, a list starts this many days before its last day.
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
    /// List `path` once per query, in order, following `next_token`; print
    /// each element of `data`.
    Pages { path: String, queries: Vec<Query> },
    /// Get the single object at `path` and print it.
    Single { path: String },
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
    /// [`DEFAULT_LIST_DAYS`] days before `until`.
    fn resolve(self, today: Date) -> Result<(Date, Date), CliError> {
        let until = self.until.unwrap_or(today);
        let since = match self.since {
            Some(since) => since,
            None => until
                .checked_sub(DEFAULT_LIST_DAYS.days())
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
/// - Collection: `start_date` / `end_date` are the days, verbatim.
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
            Ok(ListPlan::Pages {
                path,
                queries: vec![vec![
                    ("start_date".to_owned(), since.to_string()),
                    ("end_date".to_owned(), until.to_string()),
                ]],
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
            let queries = DateTimeRange::new(start, end)
                .windows()
                .map(|window| {
                    vec![
                        ("start_datetime".to_owned(), window.start().to_string()),
                        ("end_datetime".to_owned(), window.end().to_string()),
                    ]
                })
                .collect();
            Ok(ListPlan::Pages { path, queries })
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
                queries: vec![Vec::new()],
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

    const TODAY: Date = date(2026, 12, 5);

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

    #[test]
    fn collection_list_sends_the_days_verbatim() {
        let plan = list(
            "daily_sleep",
            days(Some(date(2026, 11, 1)), Some(date(2026, 11, 4))),
            false,
        );
        assert_eq!(
            plan.unwrap(),
            ListPlan::Pages {
                path: "/v2/usercollection/daily_sleep".into(),
                queries: vec![q(&[
                    ("start_date", "2026-11-01"),
                    ("end_date", "2026-11-04")
                ])],
            }
        );
    }

    #[test]
    fn collection_list_defaults_to_the_last_week_ending_today() {
        let plan = list("vo2_max", Days::default(), true).unwrap();
        assert_eq!(
            plan,
            ListPlan::Pages {
                path: "/v2/sandbox/usercollection/vO2_max".into(),
                queries: vec![q(&[
                    ("start_date", "2026-11-28"),
                    ("end_date", "2026-12-05")
                ])],
            }
        );
        // Only --until: the week before it.
        let plan = list("tag", days(None, Some(date(2026, 1, 3))), false).unwrap();
        assert_eq!(
            plan,
            ListPlan::Pages {
                path: "/v2/usercollection/tag".into(),
                queries: vec![q(&[
                    ("start_date", "2025-12-27"),
                    ("end_date", "2026-01-03")
                ])],
            }
        );
        // Only --since: until today.
        let plan = list("tag", days(Some(date(2026, 12, 1)), None), false).unwrap();
        assert_eq!(
            plan,
            ListPlan::Pages {
                path: "/v2/usercollection/tag".into(),
                queries: vec![q(&[
                    ("start_date", "2026-12-01"),
                    ("end_date", "2026-12-05")
                ])],
            }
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
                queries: vec![q(&[
                    ("start_datetime", "2026-10-31T15:00:00Z"),
                    ("end_datetime", "2026-11-04T15:00:00Z"),
                ])],
            }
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
                queries: vec![
                    q(&[
                        ("start_datetime", "2026-01-01T00:00:00Z"),
                        ("end_datetime", "2026-01-31T00:00:00Z"),
                    ]),
                    q(&[
                        ("start_datetime", "2026-01-31T00:00:00Z"),
                        ("end_datetime", "2026-03-02T00:00:00Z"),
                    ]),
                ],
            }
        );
    }

    #[test]
    fn listing_has_no_range() {
        assert_eq!(
            list("ring_configuration", Days::default(), false).unwrap(),
            ListPlan::Pages {
                path: "/v2/usercollection/ring_configuration".into(),
                queries: vec![Vec::new()],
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

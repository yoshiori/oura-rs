//! Which endpoints `sync` fetches and over which range. Pure: the stored
//! state and the clock are passed in.

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan as _};
use ouraring::{DateTimeRange, ENDPOINTS, EndpointKind};

use crate::error::CliError;
use crate::plan::resolve_endpoint;

/// Oura revises recent daily documents (a late sync from the ring, a nap
/// added to the day), so an incremental run refetches this many days before
/// the newest stored `day`.
pub const COLLECTION_OVERLAP_DAYS: i64 = 7;
/// Samples arrive when the ring syncs, which can be a day or so late; an
/// incremental run refetches this many whole UTC days before the newest
/// stored day file.
pub const SERIES_OVERLAP_DAYS: i64 = 2;
/// The span suggested in the error that asks for `--since` on a first run.
const SUGGESTED_FIRST_DAYS: i64 = 30;

/// How a synced endpoint is fetched and stored. There is deliberately no
/// variant for [`EndpointKind::Single`]: `personal_info` identifies the user
/// and must never reach the output directory, so nothing downstream of
/// [`select`] can even express syncing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncKind {
    /// Daily documents, by `start_date` / `end_date`, into `<name>.jsonl`.
    Collection,
    /// Samples, by `start_datetime` / `end_datetime`, into `<name>/<UTC day>.jsonl`.
    Series,
    /// Every document, without a range, into `<name>.jsonl`.
    Listing,
}

impl SyncKind {
    fn of(kind: EndpointKind) -> Option<Self> {
        match kind {
            EndpointKind::Collection => Some(Self::Collection),
            EndpointKind::Series => Some(Self::Series),
            EndpointKind::Listing => Some(Self::Listing),
            _ => None,
        }
    }
}

/// One endpoint to sync. Only [`select`] builds these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    name: &'static str,
    kind: SyncKind,
    day_field: Option<&'static str>,
}

impl Target {
    /// The path segment, as Oura spells it (`vO2_max`); also the file name.
    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn kind(&self) -> SyncKind {
        self.kind
    }

    /// The document field that orders a collection file (and whose newest
    /// value is the stored state): the library's
    /// [`EndpointInfo::day_field`](ouraring::EndpointInfo::day_field), `day`
    /// or `start_day`. Listings are ordered by `id` alone.
    pub fn day_field(&self) -> Option<&'static str> {
        self.day_field
    }

    /// Whether two samples at the same instant are told apart by `source`.
    /// A heart-rate sample's `source` (awake, rest, sleep, workout, session,
    /// live) says which measurement produced it, and nothing in the spec says
    /// two measurements cannot overlap; a battery level has no source.
    pub fn sample_keyed_by_source(&self) -> bool {
        self.kind == SyncKind::Series && self.name == "heartrate"
    }
}

/// The endpoints to sync: every collection, series and listing when `names`
/// is empty, else the named ones (deduplicated), in [`ENDPOINTS`] order.
pub fn select(names: &[String]) -> Result<Vec<Target>, CliError> {
    let wanted: Vec<&'static str> = if names.is_empty() {
        ENDPOINTS.iter().map(|endpoint| endpoint.name).collect()
    } else {
        let mut wanted = Vec::with_capacity(names.len());
        for name in names {
            let endpoint = resolve_endpoint(name)?;
            if SyncKind::of(endpoint.kind).is_none() {
                return Err(not_synced(endpoint.name, endpoint.kind));
            }
            wanted.push(endpoint.name);
        }
        wanted
    };
    Ok(ENDPOINTS
        .iter()
        .filter(|endpoint| wanted.contains(&endpoint.name))
        .filter_map(|endpoint| {
            SyncKind::of(endpoint.kind).map(|kind| Target {
                name: endpoint.name,
                kind,
                day_field: endpoint.day_field,
            })
        })
        .collect())
}

fn not_synced(name: &str, kind: EndpointKind) -> CliError {
    if kind == EndpointKind::Single {
        CliError::usage(format!(
            "`{name}` is never synced: it is personal identifying data, and the sync \
             directory is meant for health data that other tools read; \
             `ouraring list {name}` prints it"
        ))
    } else {
        CliError::usage(format!(
            "this version of ouraring cannot sync `{name}`; update ouraring-cli"
        ))
    }
}

/// What is stored for an endpoint before the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stored {
    /// No file (series: no directory): never synced.
    Missing,
    /// Synced before, but without any dated document or day file.
    Empty,
    /// The newest stored day (`day` / `start_day`, or a series day file's UTC date).
    Newest(Date),
}

/// The command-line options that steer the range.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    pub since: Option<Date>,
    pub full: bool,
}

/// "Today", twice: daily documents are dated in the user's local day,
/// series day files by UTC date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Today {
    pub local: Date,
    pub utc: Date,
}

impl Today {
    pub fn at(now: Timestamp, tz: &TimeZone) -> Self {
        Self {
            local: now.to_zoned_datetime(tz.clone()).date(),
            utc: now.to_zoned_datetime(TimeZone::UTC).date(),
        }
    }
}

/// What to request for one endpoint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fetch {
    /// `start_date=start&end_date=end`.
    Days { start: Date, end: Date },
    /// One request per window; the windows cover whole UTC days.
    Windows(Vec<DateTimeRange>),
    /// No range.
    Everything,
}

/// Checks the options that need no stored state.
pub fn check_options(options: Options, today: Today) -> Result<(), CliError> {
    if let Some(since) = options.since
        && since > today.local
    {
        return Err(CliError::usage(format!(
            "--since {since} is in the future (today is {}); pass a day on or before today",
            today.local
        )));
    }
    if options.full && options.since.is_none() {
        return Err(CliError::usage(
            "--full refetches from --since; pass --since YYYY-MM-DD as well",
        ));
    }
    Ok(())
}

/// Plans every target. Fails with a usage error naming the endpoints that
/// have nothing stored when `--since` is missing.
pub fn plan(
    targets: &[(Target, Stored)],
    options: Options,
    today: Today,
) -> Result<Vec<(Target, Fetch)>, CliError> {
    check_options(options, today)?;
    let mut planned = Vec::with_capacity(targets.len());
    let mut need_since = Vec::new();
    for &(target, stored) in targets {
        match plan_one(target, stored, options, today) {
            Some(fetch) => planned.push((target, fetch)),
            None => need_since.push(target.name),
        }
    }
    if need_since.is_empty() {
        return Ok(planned);
    }
    let example = today
        .local
        .checked_sub(SUGGESTED_FIRST_DAYS.days())
        .unwrap_or(today.local);
    Err(CliError::usage(format!(
        "nothing is stored yet for {}; pass --since YYYY-MM-DD to say where the first sync \
         starts (--since {example} fetches the last {SUGGESTED_FIRST_DAYS} days)",
        need_since.join(", ")
    )))
}

/// `None` when the start is unknown: a first run without `--since`.
fn plan_one(target: Target, stored: Stored, options: Options, today: Today) -> Option<Fetch> {
    let (overlap, day_today) = match target.kind {
        SyncKind::Listing => return Some(Fetch::Everything),
        SyncKind::Collection => (COLLECTION_OVERLAP_DAYS, today.local),
        SyncKind::Series => (SERIES_OVERLAP_DAYS, today.utc),
    };
    let resume = match (options.full, stored) {
        (true, _) | (false, Stored::Missing) => None,
        (false, Stored::Empty) => Some(day_today),
        (false, Stored::Newest(day)) => Some(day),
    }
    .map(|day| day.checked_sub(overlap.days()).unwrap_or(day));
    let start = match (resume, options.since) {
        (Some(resume), Some(since)) => resume.min(since),
        (Some(day), None) | (None, Some(day)) => day,
        (None, None) => return None,
    }
    // A stored day in the future (a clock or time-zone change) must not
    // produce an empty range.
    .min(day_today);
    // Today must be included. The sandbox treats `end_date` as exclusive, so
    // the range ends tomorrow (series: at the start of tomorrow, UTC).
    let end = day_today.tomorrow().unwrap_or(day_today);
    Some(match target.kind {
        // Production's daily_activity and sleep answer as if their days were
        // shifted by one (start_date=d returns day d+1 first), so the request
        // starts a day before the first wanted day. What comes back from
        // outside the range is stored too: it is Oura's data all the same.
        SyncKind::Collection => Fetch::Days {
            start: start.yesterday().unwrap_or(start),
            end,
        },
        _ => Fetch::Windows(
            DateTimeRange::new(utc_midnight(start), utc_midnight(end))
                .windows()
                .collect(),
        ),
    })
}

fn utc_midnight(day: Date) -> Timestamp {
    day.to_zoned_datetime(TimeZone::UTC)
        .map(|zoned| zoned.timestamp())
        .unwrap_or(Timestamp::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    const TODAY: Today = Today {
        local: date(2026, 12, 5),
        utc: date(2026, 12, 4),
    };

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn target(name: &str) -> Target {
        select(&names(&[name])).unwrap()[0]
    }

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn window(start: &str, end: &str) -> DateTimeRange {
        DateTimeRange::new(ts(start), ts(end))
    }

    fn plan_for(name: &str, stored: Stored, options: Options) -> Result<Fetch, CliError> {
        plan(&[(target(name), stored)], options, TODAY).map(|mut planned| planned.remove(0).1)
    }

    fn since(day: Date) -> Options {
        Options {
            since: Some(day),
            full: false,
        }
    }

    fn assert_usage<T: std::fmt::Debug>(result: Result<T, CliError>, needle: &str) {
        match result {
            Err(CliError::Usage(message)) => assert!(message.contains(needle), "{message}"),
            other => panic!("expected a usage error containing {needle:?}, got {other:?}"),
        }
    }

    #[test]
    fn by_default_every_collection_series_and_listing_is_synced_but_never_personal_info() {
        let selected = select(&[]).unwrap();
        let selected_names: Vec<&str> = selected.iter().map(Target::name).collect();
        let expected: Vec<&str> = ENDPOINTS
            .iter()
            .filter(|e| {
                matches!(
                    e.kind,
                    EndpointKind::Collection | EndpointKind::Series | EndpointKind::Listing
                )
            })
            .map(|e| e.name)
            .collect();
        assert_eq!(selected_names, expected);
        assert_eq!(selected.len(), ENDPOINTS.len() - 1);
        assert!(!selected_names.contains(&"personal_info"));
        for endpoint in ENDPOINTS.iter().filter(|e| e.kind == EndpointKind::Single) {
            assert!(!selected_names.contains(&endpoint.name));
        }
    }

    #[test]
    fn personal_info_is_refused_by_name_whatever_else_is_named() {
        for list in [
            &["personal_info"][..],
            &["daily_sleep", "personal_info"],
            &["personal_info", "heartrate"],
        ] {
            let result = select(&names(list));
            assert_usage(result, "`personal_info` is never synced");
        }
        let message = select(&names(&["personal_info"])).unwrap_err().to_string();
        assert!(message.contains("personal identifying data"), "{message}");
        assert!(message.contains("ouraring list personal_info"), "{message}");
    }

    #[test]
    fn named_endpoints_are_resolved_deduplicated_and_kept_in_table_order() {
        let selected = select(&names(&["workout", "vo2_max", "heartrate", "workout"])).unwrap();
        assert_eq!(
            selected,
            vec![
                Target {
                    name: "heartrate",
                    kind: SyncKind::Series,
                    day_field: None,
                },
                Target {
                    name: "vO2_max",
                    kind: SyncKind::Collection,
                    day_field: Some("day"),
                },
                Target {
                    name: "workout",
                    kind: SyncKind::Collection,
                    day_field: Some("day"),
                },
            ]
        );
        assert_usage(select(&names(&["sleeps"])), "unknown endpoint `sleeps`");
        assert_usage(select(&names(&[""])), "unknown endpoint");
    }

    #[test]
    fn day_fields_follow_the_spec() {
        for endpoint in select(&[]).unwrap() {
            let expected = match endpoint.name() {
                "enhanced_tag" | "rest_mode_period" => Some("start_day"),
                "heartrate" | "ring_battery_level" | "ring_configuration" => None,
                _ => Some("day"),
            };
            assert_eq!(endpoint.day_field(), expected, "{}", endpoint.name());
        }
        assert!(target("heartrate").sample_keyed_by_source());
        assert!(!target("ring_battery_level").sample_keyed_by_source());
    }

    #[test]
    fn a_first_run_starts_the_day_before_since_and_ends_tomorrow() {
        assert_eq!(
            plan_for("daily_sleep", Stored::Missing, since(date(2026, 11, 1))).unwrap(),
            Fetch::Days {
                start: date(2026, 10, 31),
                end: date(2026, 12, 6)
            }
        );
        // Series use the UTC day: today is 2026-12-04 in UTC here.
        assert_eq!(
            plan_for("heartrate", Stored::Missing, since(date(2026, 12, 1))).unwrap(),
            Fetch::Windows(vec![window("2026-12-01T00:00:00Z", "2026-12-05T00:00:00Z")])
        );
    }

    #[test]
    fn a_first_run_without_since_is_a_usage_error_naming_the_endpoints() {
        let targets = [
            (target("daily_sleep"), Stored::Newest(date(2026, 12, 1))),
            (target("heartrate"), Stored::Missing),
            (target("tag"), Stored::Missing),
            (target("ring_configuration"), Stored::Missing),
        ];
        let result = plan(&targets, Options::default(), TODAY);
        assert_usage(
            result,
            "nothing is stored yet for heartrate, tag; pass --since",
        );
        let message = plan(&targets, Options::default(), TODAY)
            .unwrap_err()
            .to_string();
        assert!(message.contains("--since 2026-11-05"), "{message}");
        assert!(!message.contains("daily_sleep"), "{message}");
        assert!(!message.contains("ring_configuration"), "{message}");
    }

    #[test]
    fn later_runs_refetch_the_overlap_through_tomorrow() {
        assert_eq!(
            plan_for(
                "daily_sleep",
                Stored::Newest(date(2026, 12, 4)),
                Options::default()
            )
            .unwrap(),
            Fetch::Days {
                start: date(2026, 11, 26),
                end: date(2026, 12, 6)
            }
        );
        assert_eq!(
            plan_for(
                "heartrate",
                Stored::Newest(date(2026, 12, 4)),
                Options::default()
            )
            .unwrap(),
            Fetch::Windows(vec![window("2026-12-02T00:00:00Z", "2026-12-05T00:00:00Z")])
        );
    }

    #[test]
    fn an_endpoint_synced_without_data_refetches_only_the_overlap() {
        assert_eq!(
            plan_for("tag", Stored::Empty, Options::default()).unwrap(),
            Fetch::Days {
                start: date(2026, 11, 27),
                end: date(2026, 12, 6)
            }
        );
        assert_eq!(
            plan_for("ring_battery_level", Stored::Empty, Options::default()).unwrap(),
            Fetch::Windows(vec![window("2026-12-02T00:00:00Z", "2026-12-05T00:00:00Z")])
        );
    }

    #[test]
    fn since_moves_the_start_earlier_but_never_later() {
        let stored = Stored::Newest(date(2026, 12, 1));
        assert_eq!(
            plan_for("daily_sleep", stored, since(date(2026, 1, 1))).unwrap(),
            Fetch::Days {
                start: date(2025, 12, 31),
                end: date(2026, 12, 6)
            }
        );
        assert_eq!(
            plan_for("daily_sleep", stored, since(date(2026, 12, 3))).unwrap(),
            Fetch::Days {
                start: date(2026, 11, 23),
                end: date(2026, 12, 6)
            }
        );
        // A long series backfill is split into 30-day windows.
        assert_eq!(
            plan_for(
                "heartrate",
                Stored::Newest(date(2026, 12, 1)),
                since(date(2026, 10, 1))
            )
            .unwrap(),
            Fetch::Windows(vec![
                window("2026-10-01T00:00:00Z", "2026-10-31T00:00:00Z"),
                window("2026-10-31T00:00:00Z", "2026-11-30T00:00:00Z"),
                window("2026-11-30T00:00:00Z", "2026-12-05T00:00:00Z"),
            ])
        );
    }

    #[test]
    fn full_ignores_the_stored_state_and_starts_the_day_before_since() {
        let full = Options {
            since: Some(date(2026, 11, 30)),
            full: true,
        };
        for stored in [
            Stored::Missing,
            Stored::Empty,
            Stored::Newest(date(2026, 1, 1)),
            Stored::Newest(date(2026, 12, 5)),
        ] {
            assert_eq!(
                plan_for("daily_sleep", stored, full).unwrap(),
                Fetch::Days {
                    start: date(2026, 11, 29),
                    end: date(2026, 12, 6)
                }
            );
        }
        assert_usage(
            plan_for(
                "daily_sleep",
                Stored::Empty,
                Options {
                    since: None,
                    full: true,
                },
            ),
            "--full refetches from --since",
        );
    }

    #[test]
    fn listings_are_fetched_whole_whatever_is_stored() {
        for stored in [
            Stored::Missing,
            Stored::Empty,
            Stored::Newest(date(2026, 1, 1)),
        ] {
            assert_eq!(
                plan_for("ring_configuration", stored, Options::default()).unwrap(),
                Fetch::Everything
            );
        }
    }

    #[test]
    fn since_in_the_future_is_refused() {
        assert_usage(
            plan_for("daily_sleep", Stored::Missing, since(date(2026, 12, 6))),
            "--since 2026-12-06 is in the future",
        );
        assert!(plan_for("daily_sleep", Stored::Missing, since(date(2026, 12, 5))).is_ok());
    }

    #[test]
    fn a_stored_day_in_the_future_still_covers_today() {
        assert_eq!(
            plan_for(
                "daily_sleep",
                Stored::Newest(date(2027, 6, 1)),
                Options::default()
            )
            .unwrap(),
            Fetch::Days {
                start: date(2026, 12, 4),
                end: date(2026, 12, 6)
            }
        );
    }

    #[test]
    fn today_is_local_for_days_and_utc_for_series() {
        let tokyo = TimeZone::fixed(jiff::tz::Offset::constant(9));
        // 2026-12-05 08:00 in Tokyo is still 2026-12-04 in UTC.
        let today = Today::at(ts("2026-12-04T23:00:00Z"), &tokyo);
        assert_eq!(today, TODAY);
    }
}

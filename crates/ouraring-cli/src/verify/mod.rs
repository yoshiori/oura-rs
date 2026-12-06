//! `verify`: compare the typed models with real responses.
//!
//! A maintainer tool, hidden from `--help`. It fetches every endpoint's raw
//! JSON over a date range, decodes each document into its model, and
//! reports where the two disagree, then probes a few open questions about
//! the API (bound inclusivity, pagination, get-by-ID). The report is meant
//! to be pasted into chats and issues, so it is built only from the types of
//! [`report`], which cannot hold a response value (see [`safe`]).

pub mod decode;
pub mod model;
pub mod report;
pub mod safe;
pub mod tally;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Write;
use std::path::Path;

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ToSpan as _};
use ouraring::{Client, DateTimeRange, ENDPOINTS, EndpointInfo, EndpointKind};
use serde_json::Value;

use crate::error::CliError;
use crate::plan::{resolve_endpoint, start_of_day, usercollection_path};
use crate::sync::store::write_atomically;
use model::Model;
use report::{
    EndDate, EndDatetime, EndpointReport, ErrorKind, Fetched, GetById, MAX_DIFFERING_PATHS, Probe,
    ProbeResult, Probes, Report, Stability, Status, Stopped, Verdict, WindowBoundaries,
};
use safe::SafePath;
use tally::Tally;

/// Daily collections are requested in chunks of this many days, so that a
/// failure is limited to one chunk and no response is very large.
const CHUNK_DAYS: i64 = 90;
/// The half-width of the requests that probe `end_datetime`.
const PROBE_SPAN: SignedDuration = SignedDuration::from_hours(1);
/// The window fetched twice to check that a series is stable.
const STABILITY_SPAN: SignedDuration = SignedDuration::from_hours(48);
/// The series whose samples the time probes use.
const PROBED_SERIES: &str = "heartrate";

/// What `ouraring verify` was asked to do.
#[derive(Debug, Clone)]
pub struct Options {
    pub since: Date,
    pub until: Date,
    pub endpoints: Vec<EndpointInfo>,
    pub sandbox: bool,
}

/// Resolves `--endpoints` (all of them when empty), in table order.
pub fn select(names: &[String]) -> Result<Vec<EndpointInfo>, CliError> {
    if names.is_empty() {
        return Ok(ENDPOINTS.to_vec());
    }
    let chosen: BTreeSet<&str> = names
        .iter()
        .map(|name| resolve_endpoint(name).map(|e| e.name))
        .collect::<Result<_, _>>()?;
    Ok(ENDPOINTS
        .iter()
        .filter(|e| chosen.contains(e.name))
        .copied()
        .collect())
}

/// Runs the checks, prints the Markdown report on `stdout` (and writes the
/// JSON report to `report_file`), and fails unless the verdict is a match.
pub async fn run(
    client: &Client,
    options: &Options,
    tz: &TimeZone,
    report_file: Option<&Path>,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> Result<(), CliError> {
    let series_range = DateTimeRange::new(
        start_of_day(options.since, tz)?,
        start_of_day(
            options
                .until
                .tomorrow()
                .map_err(|e| CliError::usage(format!("--until is too late ({e})")))?,
            tz,
        )?,
    );
    let mut fetcher = Fetcher {
        client,
        sandbox: options.sandbox,
        requests: 0,
    };
    let mut memo = Memo::default();
    let mut endpoints = Vec::new();
    let mut stopped = None;
    for (i, &endpoint) in options.endpoints.iter().enumerate() {
        let checked =
            check_endpoint(&mut fetcher, endpoint, options, series_range, &mut memo).await;
        let _ = writeln!(stderr, "ouraring: verify: {}", progress(&checked));
        if let Status::Failed { error } = &checked.status
            && error.stops_the_run()
        {
            stopped = Some(Stopped {
                endpoint: endpoint.name,
                error: error.clone(),
                not_attempted: options.endpoints[i + 1..].iter().map(|e| e.name).collect(),
            });
        }
        endpoints.push(checked);
        if stopped.is_some() {
            break;
        }
    }
    let mut probes = Probes {
        window_boundaries: std::mem::take(&mut memo.boundaries),
        ..Probes::default()
    };
    if stopped.is_none() {
        let _ = writeln!(stderr, "ouraring: verify: probing");
        if let Err((endpoint, error)) = run_probes(&mut fetcher, &memo, &mut probes).await {
            stopped = Some(Stopped {
                endpoint,
                error,
                not_attempted: Vec::new(),
            });
        }
    }
    if let Some(stop) = &stopped {
        let _ = writeln!(
            stderr,
            "ouraring: verify: stopped at {}: {}",
            stop.endpoint, stop.error
        );
    }
    let verdict = Report::verdict_of(&endpoints, &probes, stopped.is_some());
    let report = Report {
        command: "ouraring verify",
        version: env!("CARGO_PKG_VERSION"),
        sandbox: options.sandbox,
        since: options.since,
        until: options.until,
        requests: fetcher.requests,
        endpoints,
        probes,
        stopped,
        verdict,
    };
    if let Some(path) = report_file {
        let mut json = serde_json::to_vec_pretty(&report)
            .map_err(|e| CliError::other(format!("could not encode the report ({e})")))?;
        json.push(b'\n');
        write_atomically(path, &json)?;
    }
    stdout
        .write_all(report.markdown().as_bytes())
        .and_then(|()| stdout.flush())
        .map_err(|e| CliError::other(format!("could not print the report ({e})")))?;
    match report.verdict {
        Verdict::Match => Ok(()),
        Verdict::Mismatch => Err(CliError::other(
            "the models disagree with the responses; see the report",
        )),
        Verdict::Incomplete => Err(CliError::other(
            "not every endpoint could be checked; see the report",
        )),
    }
}

fn progress(e: &EndpointReport) -> String {
    match &e.status {
        Status::Checked => format!(
            "{}: {} in {}",
            e.endpoint,
            report::plural(e.findings.documents, "document", "documents"),
            report::plural(e.requests, "request", "requests")
        ),
        Status::Failed { error } => format!("{}: failed: {error}", e.endpoint),
        Status::NotInTheSandbox => format!("{}: not in the sandbox", e.endpoint),
    }
}

/// Sends the requests and counts them.
struct Fetcher<'a> {
    client: &'a Client,
    sandbox: bool,
    requests: u64,
}

/// One response of a list.
struct Listed {
    items: Vec<Value>,
    has_next: bool,
}

type Query = Vec<(&'static str, String)>;

impl Fetcher<'_> {
    fn path(&self, name: &str) -> String {
        usercollection_path(name, self.sandbox)
    }

    /// Lists `name`, following `next_token`, one response at a time.
    async fn pages(&mut self, name: &str, query: &Query) -> Result<Vec<Listed>, ouraring::Error> {
        let query: Vec<(&str, &str)> = query.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let mut pages = self.client.raw().list(&self.path(name), &query);
        let mut listed = Vec::new();
        loop {
            self.requests += 1;
            match pages.next_page().await {
                Ok(Some(page)) => listed.push(Listed {
                    has_next: page.next_token().is_some(),
                    items: page.into_items(),
                }),
                Ok(None) => {
                    // The pager knew it was done; nothing was sent.
                    self.requests -= 1;
                    return Ok(listed);
                }
                Err(error) => return Err(error),
            }
        }
    }

    async fn all(&mut self, name: &str, query: &Query) -> Result<Vec<Value>, ouraring::Error> {
        Ok(self
            .pages(name, query)
            .await?
            .into_iter()
            .flat_map(|page| page.items)
            .collect())
    }

    async fn get(&mut self, path: &str) -> Result<Value, ouraring::Error> {
        self.requests += 1;
        self.client.raw().get(path, &[]).await
    }
}

/// Response material the probes need, kept in memory only.
#[derive(Default)]
struct Memo {
    /// Each daily collection's days in the range that have a document, in
    /// table order: `end_date` is probed on each, since its meaning differs
    /// between endpoints.
    days: Vec<(&'static str, BTreeSet<Date>)>,
    /// The time of a heart rate sample.
    sample_at: Option<Timestamp>,
    /// The first listed document of each collection and listing, by ID.
    first: Vec<(&'static str, String, Value)>,
    boundaries: Vec<WindowBoundaries>,
}

impl Memo {
    fn note(&mut self, endpoint: EndpointInfo, item: &Value, options: &Options) {
        if matches!(
            endpoint.kind,
            EndpointKind::Collection | EndpointKind::Listing
        ) && !self.first.iter().any(|(name, _, _)| *name == endpoint.name)
            && let Some(id) = item.get("id").and_then(Value::as_str)
        {
            self.first
                .push((endpoint.name, id.to_owned(), item.clone()));
        }
        if let Some(field) = endpoint.day_field
            && let Some(day) = day_of(item, field)
            && (options.since..=options.until).contains(&day)
        {
            match self
                .days
                .iter_mut()
                .find(|(name, _)| *name == endpoint.name)
            {
                Some((_, days)) => {
                    days.insert(day);
                }
                None => self.days.push((endpoint.name, BTreeSet::from([day]))),
            }
        }
        if self.sample_at.is_none() && endpoint.name == PROBED_SERIES {
            self.sample_at = timestamp_of(item);
        }
    }
}

fn day_of(item: &Value, field: &str) -> Option<Date> {
    item.get(field)?.as_str()?.parse().ok()
}

/// The day to probe `end_date` on: the first day `d` whose next day has a
/// document too, so that a shift by one day shows; else the first day.
fn probe_day(days: &BTreeSet<Date>) -> Option<Date> {
    days.iter()
        .copied()
        .find(|d| d.tomorrow().is_ok_and(|next| days.contains(&next)))
        .or_else(|| days.first().copied())
}

fn timestamp_of(item: &Value) -> Option<Timestamp> {
    item.get("timestamp")?.as_str()?.parse().ok()
}

/// What identifies a sample: its instant and, for heart rate, its source.
fn sample_key(item: &Value) -> Option<(Timestamp, Option<String>)> {
    let source = item
        .get("source")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some((timestamp_of(item)?, source))
}

/// `[since, until]` as chunks of [`CHUNK_DAYS`] that share their boundary
/// day, so that nothing is missed whether or not `end_date` is inclusive;
/// the documents of the shared days are deduplicated by ID.
fn chunks(since: Date, until: Date) -> Vec<(Date, Date)> {
    let mut chunks = Vec::new();
    let mut start = since;
    loop {
        let end = start
            .checked_add(CHUNK_DAYS.days())
            .map_or(until, |end| end.min(until));
        chunks.push((start, end));
        if end >= until {
            return chunks;
        }
        start = end;
    }
}

async fn check_endpoint(
    fetcher: &mut Fetcher<'_>,
    endpoint: EndpointInfo,
    options: &Options,
    series_range: DateTimeRange,
    memo: &mut Memo,
) -> EndpointReport {
    let model = model::for_endpoint(endpoint.name);
    let mut scan = Scan {
        tally: model.map(Tally::new),
        pages: 0,
        pages_with_next_token: 0,
    };
    let before = fetcher.requests;
    let status = if endpoint.kind == EndpointKind::Single && options.sandbox {
        Status::NotInTheSandbox
    } else {
        let result = match endpoint.kind {
            EndpointKind::Collection => {
                scan_collection(fetcher, endpoint, options, memo, &mut scan).await
            }
            EndpointKind::Listing => {
                scan_query(fetcher, endpoint, options, memo, &mut scan, &Vec::new()).await
            }
            EndpointKind::Series => {
                scan_series(fetcher, endpoint, options, series_range, memo, &mut scan).await
            }
            EndpointKind::Single => scan_single(fetcher, endpoint, &mut scan).await,
            _ => Err(None),
        };
        match result {
            Ok(()) if scan.tally.is_some() => Status::Checked,
            Ok(()) | Err(None) => Status::Failed {
                error: ErrorKind::Other,
            },
            Err(Some(error)) => Status::Failed { error },
        }
    };
    let mut findings = scan.tally.map(Tally::finish).unwrap_or_default();
    findings.set_aside_known_fields(endpoint.name);
    EndpointReport {
        endpoint: endpoint.name,
        status,
        requests: fetcher.requests - before,
        pages: scan.pages,
        pages_with_next_token: scan.pages_with_next_token,
        findings,
    }
}

struct Scan {
    /// `None` only for an endpoint this version has no model for.
    tally: Option<Tally>,
    pages: u64,
    pages_with_next_token: u64,
}

impl Scan {
    fn add(&mut self, item: &Value) {
        if let Some(tally) = &mut self.tally {
            tally.add(item);
        }
    }
}

/// `Err(None)`: the endpoint cannot be checked by this version.
type ScanResult = Result<(), Option<ErrorKind>>;

fn failed(error: &ouraring::Error) -> Option<ErrorKind> {
    Some(ErrorKind::of(error))
}

async fn scan_collection(
    fetcher: &mut Fetcher<'_>,
    endpoint: EndpointInfo,
    options: &Options,
    memo: &mut Memo,
    scan: &mut Scan,
) -> ScanResult {
    let mut seen = HashSet::new();
    for (start, end) in chunks(options.since, options.until) {
        let query = vec![
            ("start_date", start.to_string()),
            ("end_date", end.to_string()),
        ];
        let pages = fetcher
            .pages(endpoint.name, &query)
            .await
            .map_err(|e| failed(&e))?;
        for page in pages {
            scan.pages += 1;
            scan.pages_with_next_token += u64::from(page.has_next);
            for item in &page.items {
                let id = item.get("id").and_then(Value::as_str);
                if id.is_some_and(|id| !seen.insert(id.to_owned())) {
                    continue; // from the day two chunks share
                }
                memo.note(endpoint, item, options);
                scan.add(item);
            }
        }
    }
    Ok(())
}

async fn scan_query(
    fetcher: &mut Fetcher<'_>,
    endpoint: EndpointInfo,
    options: &Options,
    memo: &mut Memo,
    scan: &mut Scan,
    query: &Query,
) -> ScanResult {
    let pages = fetcher
        .pages(endpoint.name, query)
        .await
        .map_err(|e| failed(&e))?;
    for page in pages {
        scan.pages += 1;
        scan.pages_with_next_token += u64::from(page.has_next);
        for item in &page.items {
            memo.note(endpoint, item, options);
            scan.add(item);
        }
    }
    Ok(())
}

async fn scan_single(
    fetcher: &mut Fetcher<'_>,
    endpoint: EndpointInfo,
    scan: &mut Scan,
) -> ScanResult {
    let path = fetcher.path(endpoint.name);
    let document = fetcher.get(&path).await.map_err(|e| failed(&e))?;
    scan.pages += 1;
    scan.add(&document);
    Ok(())
}

/// Lists the series in 30-day windows that share their boundary instant,
/// counting the samples that fall exactly on one; a sample returned by both
/// windows is counted once.
async fn scan_series(
    fetcher: &mut Fetcher<'_>,
    endpoint: EndpointInfo,
    options: &Options,
    range: DateTimeRange,
    memo: &mut Memo,
    scan: &mut Scan,
) -> ScanResult {
    let windows: Vec<DateTimeRange> = range.windows().collect();
    let mut bounds = WindowBoundaries {
        endpoint: endpoint.name,
        boundaries: windows.len().saturating_sub(1) as u64,
        ..WindowBoundaries::default()
    };
    let mut at_previous_end = HashSet::new();
    let mut result = Ok(());
    for (i, window) in windows.iter().enumerate() {
        let query = crate::plan::window_query(window);
        let (start, end) = (
            crate::plan::window_start(window),
            crate::plan::window_end(window),
        );
        let pages = match fetcher.pages(endpoint.name, &query).await {
            Ok(pages) => pages,
            Err(error) => {
                result = Err(failed(&error));
                break;
            }
        };
        let is_last = i + 1 == windows.len();
        let mut at_this_end = HashSet::new();
        for page in pages {
            scan.pages += 1;
            scan.pages_with_next_token += u64::from(page.has_next);
            for item in &page.items {
                let key = sample_key(item);
                let at = key.as_ref().map(|(at, _)| *at);
                if i > 0 && at.is_some() && at == start {
                    bounds.at_start_of_window += 1;
                    if key.as_ref().is_some_and(|k| at_previous_end.contains(k)) {
                        bounds.duplicates += 1;
                        continue;
                    }
                }
                if !is_last && at.is_some() && at == end {
                    bounds.at_end_of_window += 1;
                    at_this_end.extend(key);
                }
                memo.note(endpoint, item, options);
                scan.add(item);
            }
        }
        at_previous_end = at_this_end;
    }
    memo.boundaries.push(bounds);
    result
}

/// Runs the probes in order; on an error that stops the run, returns the
/// endpoint and the error.
async fn run_probes(
    fetcher: &mut Fetcher<'_>,
    memo: &Memo,
    probes: &mut Probes,
) -> Result<(), (&'static str, ErrorKind)> {
    fn settle<T>(
        endpoint: &'static str,
        result: Result<T, ouraring::Error>,
    ) -> Result<ProbeResult<T>, (&'static str, ErrorKind)> {
        match result {
            Ok(value) => Ok(ProbeResult::Done(value)),
            Err(error) => {
                let error = ErrorKind::of(&error);
                if error.stops_the_run() {
                    Err((endpoint, error))
                } else {
                    Ok(ProbeResult::Failed { error })
                }
            }
        }
    }

    for (endpoint, days) in &memo.days {
        let (Some(day), Some(field)) = (
            probe_day(days),
            resolve_endpoint(endpoint).ok().and_then(|e| e.day_field),
        ) else {
            continue;
        };
        let result = settle(
            endpoint,
            probe_end_date(fetcher, endpoint, field, day).await,
        )?;
        probes.end_date.push(Probe { endpoint, result });
    }
    if let Some(at) = memo.sample_at {
        let result = settle(PROBED_SERIES, probe_end_datetime(fetcher, at).await)?;
        probes.end_datetime = Some(Probe {
            endpoint: PROBED_SERIES,
            result,
        });
        let result = settle(PROBED_SERIES, probe_stability(fetcher, at).await)?;
        probes.stability = Some(Probe {
            endpoint: PROBED_SERIES,
            result,
        });
    }
    for (endpoint, id, listed) in &memo.first {
        let Some(model) = model::for_endpoint(endpoint) else {
            continue;
        };
        let result = settle(
            endpoint,
            probe_get_by_id(fetcher, endpoint, id, listed, model).await,
        )?;
        probes.get_by_id.push(GetById { endpoint, result });
    }
    Ok(())
}

async fn probe_end_date(
    fetcher: &mut Fetcher<'_>,
    endpoint: &str,
    field: &str,
    day: Date,
) -> Result<EndDate, ouraring::Error> {
    let next = day.tomorrow().unwrap_or(day);
    let one_day = fetcher
        .all(
            endpoint,
            &vec![
                ("start_date", day.to_string()),
                ("end_date", day.to_string()),
            ],
        )
        .await?;
    let two_days = fetcher
        .all(
            endpoint,
            &vec![
                ("start_date", day.to_string()),
                ("end_date", next.to_string()),
            ],
        )
        .await?;
    let has = |items: &[Value], d: Date| items.iter().any(|item| day_of(item, field) == Some(d));
    Ok(EndDate::new(
        one_day.len() as u64,
        has(&one_day, day),
        two_days.len() as u64,
        has(&two_days, day),
        has(&two_days, next),
    ))
}

fn datetime_query(start: Timestamp, end: Timestamp) -> Query {
    vec![
        ("start_datetime", start.to_string()),
        ("end_datetime", end.to_string()),
    ]
}

async fn probe_end_datetime(
    fetcher: &mut Fetcher<'_>,
    at: Timestamp,
) -> Result<EndDatetime, ouraring::Error> {
    let span = |sign: i32| at.checked_add(PROBE_SPAN * sign).unwrap_or(at);
    let before = fetcher
        .all(PROBED_SERIES, &datetime_query(span(-1), at))
        .await?;
    let after = fetcher
        .all(PROBED_SERIES, &datetime_query(at, span(1)))
        .await?;
    let has = |items: &[Value]| items.iter().any(|item| timestamp_of(item) == Some(at));
    Ok(EndDatetime::new(
        before.len() as u64,
        has(&before),
        after.len() as u64,
        has(&after),
    ))
}

async fn probe_stability(
    fetcher: &mut Fetcher<'_>,
    at: Timestamp,
) -> Result<Stability, ouraring::Error> {
    let half = STABILITY_SPAN / 2;
    let query = datetime_query(
        at.checked_sub(half).unwrap_or(at),
        at.checked_add(half).unwrap_or(at),
    );
    let first = fetcher.all(PROBED_SERIES, &query).await?;
    let second = fetcher.all(PROBED_SERIES, &query).await?;
    let by_key = |items: &[Value]| -> BTreeMap<(Timestamp, Option<String>), Value> {
        items
            .iter()
            .filter_map(|item| Some((sample_key(item)?, item.clone())))
            .collect()
    };
    let (a, b) = (by_key(&first), by_key(&second));
    Ok(Stability {
        first_samples: first.len() as u64,
        second_samples: second.len() as u64,
        only_in_first: a.keys().filter(|k| !b.contains_key(*k)).count() as u64,
        only_in_second: b.keys().filter(|k| !a.contains_key(*k)).count() as u64,
        changed: a
            .iter()
            .filter(|(k, v)| b.get(*k).is_some_and(|w| w != *v))
            .count() as u64,
    })
}

async fn probe_get_by_id(
    fetcher: &mut Fetcher<'_>,
    endpoint: &str,
    id: &str,
    listed: &Value,
    model: Model,
) -> Result<Fetched, ouraring::Error> {
    let path = format!("{}/{id}", fetcher.path(endpoint));
    let fetched = fetcher.get(&path).await?;
    let mut differing = BTreeSet::new();
    json_diff(listed, &fetched, &SafePath::root(), &mut differing);
    Ok(Fetched {
        decodes: (model.check)(&fetched).is_ok(),
        equals_listed: (model.same)(listed, &fetched),
        differing_paths: differing.into_iter().take(MAX_DIFFERING_PATHS).collect(),
    })
}

/// Collects the paths where `a` and `b` differ (an array of a different
/// length differs as a whole).
fn json_diff(a: &Value, b: &Value, at: &SafePath, out: &mut BTreeSet<SafePath>) {
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            for key in a.keys().chain(b.keys()) {
                match (a.get(key), b.get(key)) {
                    (Some(x), Some(y)) => json_diff(x, y, &at.key(key), out),
                    _ => {
                        out.insert(at.key(key));
                    }
                }
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (x, y) in a.iter().zip(b) {
                json_diff(x, y, &at.element(), out);
            }
        }
        _ if a != b => {
            out.insert(at.clone());
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use serde_json::json;

    #[test]
    fn chunks_share_their_boundary_day_and_cover_the_range() {
        assert_eq!(
            chunks(date(2026, 11, 1), date(2026, 11, 1)),
            [(date(2026, 11, 1), date(2026, 11, 1))]
        );
        assert_eq!(
            chunks(date(2026, 1, 1), date(2026, 3, 31)),
            [(date(2026, 1, 1), date(2026, 3, 31))]
        );
        assert_eq!(
            chunks(date(2026, 1, 1), date(2026, 4, 1)),
            [(date(2026, 1, 1), date(2026, 4, 1)),]
        );
        assert_eq!(
            chunks(date(2026, 1, 1), date(2026, 4, 2)),
            [
                (date(2026, 1, 1), date(2026, 4, 1)),
                (date(2026, 4, 1), date(2026, 4, 2)),
            ]
        );
        let three_years = chunks(date(2023, 12, 5), date(2026, 12, 5));
        assert_eq!(three_years.len(), 13);
        assert_eq!(three_years.first().unwrap().0, date(2023, 12, 5));
        assert_eq!(three_years.last().unwrap().1, date(2026, 12, 5));
        for pair in three_years.windows(2) {
            assert_eq!(pair[0].1, pair[1].0);
        }
    }

    #[test]
    fn select_keeps_table_order_and_accepts_the_alias() {
        let names = |s: &[&str]| {
            select(&s.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>())
                .unwrap()
                .iter()
                .map(|e| e.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(&["workout", "vo2_max", "daily_sleep", "workout"]),
            ["daily_sleep", "vO2_max", "workout"]
        );
        assert_eq!(names(&[]).len(), ENDPOINTS.len());
        assert_eq!(select(&["nope".to_owned()]).unwrap_err().exit_code(), 2);
    }

    #[test]
    fn json_diff_lists_differing_paths_only() {
        let mut out = BTreeSet::new();
        json_diff(
            &json!({"a": 1, "b": {"c": "x", "d": [1, 2]}, "e": [1], "only_a": null, "same": [{"k": 1}]}),
            &json!({"a": 2, "b": {"c": "x", "d": [1, 3]}, "e": [1, 2], "only_b": 0, "same": [{"k": 1}]}),
            &SafePath::root(),
            &mut out,
        );
        let shown: Vec<String> = out.iter().map(ToString::to_string).collect();
        assert_eq!(shown, ["a", "b.d[]", "e", "only_a", "only_b"]);
    }

    #[test]
    fn sample_keys_use_the_instant_and_the_source() {
        let a = json!({"timestamp": "2026-11-01T00:00:00.000Z", "source": "rest"});
        let b = json!({"timestamp": "2026-11-01T09:00:00+09:00", "source": "rest"});
        let c = json!({"timestamp": "2026-11-01T00:00:00Z", "source": "awake"});
        assert_eq!(sample_key(&a), sample_key(&b));
        assert_ne!(sample_key(&a), sample_key(&c));
        assert_eq!(sample_key(&json!({"source": "rest"})), None);
    }
}

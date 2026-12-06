//! `sync`: keep a local copy of the user's Oura data as JSON Lines.
//!
//! The run: select the endpoints ([`plan::select`], which cannot select
//! `personal_info`), lock the directory ([`store::OutDir::open`]), read what
//! is stored, plan each range ([`plan::plan`]), then fetch and merge one
//! endpoint at a time. Every file is replaced atomically, and only after
//! everything it depends on was fetched and merged, so a failure or an
//! interruption leaves each file either as it was or fully updated.

pub mod merge;
pub mod plan;
pub mod store;

use std::io::Write;
use std::ops::RangeBounds as _;
use std::path::Path;

use ouraring::{Client, DateTimeRange, ENDPOINTS, EndpointKind};

use crate::error::CliError;
use crate::json::Json;
use crate::plan::usercollection_path;
use merge::{Buckets, Document, DocumentCounts, Sample};
use plan::{Fetch, Options, Stored, SyncKind, Target, Today};
use store::OutDir;

/// Locks `dir` for this run (creating it if needed).
pub fn open(dir: &Path) -> Result<OutDir, CliError> {
    let series: Vec<&str> = ENDPOINTS
        .iter()
        .filter(|endpoint| endpoint.kind == EndpointKind::Series)
        .map(|endpoint| endpoint.name)
        .collect();
    OutDir::open(dir, &series)
}

/// An endpoint with its fetch, or with the reason it cannot be synced.
pub type Planned = (Target, Result<Fetch, CliError>);

/// Reads what is stored for each target and plans its fetch. A target whose
/// files cannot be read gets its error instead; a first run without
/// `--since` fails the whole command with a usage error.
pub fn prepare(
    out: &OutDir,
    targets: &[Target],
    options: Options,
    today: Today,
) -> Result<Vec<Planned>, CliError> {
    let states: Vec<(Target, Result<Stored, CliError>)> = targets
        .iter()
        .map(|&target| (target, read_state(out, target)))
        .collect();
    let readable: Vec<(Target, Stored)> = states
        .iter()
        .filter_map(|(target, state)| state.as_ref().ok().map(|&stored| (*target, stored)))
        .collect();
    let mut planned = plan::plan(&readable, options, today)?;
    Ok(states
        .into_iter()
        .map(|(target, state)| {
            let fetch = state.and_then(|_| {
                let index = planned
                    .iter()
                    .position(|(planned_target, _)| *planned_target == target)
                    .ok_or_else(|| {
                        CliError::other("internal error: an endpoint was not planned")
                    })?;
                Ok(planned.swap_remove(index).1)
            });
            (target, fetch)
        })
        .collect())
}

fn read_state(out: &OutDir, target: Target) -> Result<Stored, CliError> {
    match target.kind() {
        SyncKind::Collection | SyncKind::Listing => {
            let file = out.collection_file(target.name());
            let Some(text) = store::read_text(&file)? else {
                return Ok(Stored::Missing);
            };
            let documents = merge::parse_documents(&text, target.day_field())
                .map_err(|e| corrupt(&file, &e))?;
            Ok(merge::newest_day(&documents).map_or(Stored::Empty, Stored::Newest))
        }
        SyncKind::Series => {
            let days = store::stored_days(&out.series_dir(target.name()))?;
            Ok(match days {
                None => Stored::Missing,
                Some(days) => days.into_iter().max().map_or(Stored::Empty, Stored::Newest),
            })
        }
    }
}

fn corrupt(file: &Path, error: &merge::LineError) -> CliError {
    CliError::other(format!(
        "{} line {}: {}; the file was left as it is: fix or delete that line, or move the \
         file away and sync again with --since",
        file.display(),
        error.line,
        error.reason
    ))
}

/// What a successful endpoint did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Summary {
    Documents(DocumentCounts),
    Samples(SampleCounts),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct SampleCounts {
    fetched: usize,
    new: usize,
    updated: usize,
    removed: usize,
    files_written: usize,
}

impl std::fmt::Display for Summary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Documents(c) => write!(
                f,
                "{} fetched, {} new, {} updated, {} total",
                c.fetched, c.new, c.updated, c.total
            ),
            Self::Samples(c) => write!(
                f,
                "{} fetched, {} new, {} updated, {} removed, {} day files written",
                c.fetched, c.new, c.updated, c.removed, c.files_written
            ),
        }
    }
}

/// Fetches and stores every planned target, reporting each on `stderr`.
/// One endpoint failing does not stop the others, except when continuing
/// cannot help: Oura's rate limit, or a login that is missing or rejected.
pub async fn run(
    client: &Client,
    out: &OutDir,
    planned: Vec<Planned>,
    sandbox: bool,
    quiet: bool,
    stderr: &mut dyn Write,
) -> Result<(), CliError> {
    let total = planned.len();
    let mut failed: Vec<&str> = Vec::new();
    let mut skipped: Vec<&str> = Vec::new();
    let mut stopped_by: Option<&str> = None;
    for (target, fetch) in planned {
        let name = target.name();
        if stopped_by.is_some() {
            skipped.push(name);
            continue;
        }
        let result = match fetch {
            Ok(fetch) => sync_target(client, out, target, &fetch, sandbox).await,
            Err(error) => Err(error),
        };
        match result {
            Ok(summary) => {
                if !quiet {
                    let _ = writeln!(stderr, "ouraring: {name}: {summary}");
                }
            }
            Err(error) => {
                let _ = writeln!(stderr, "ouraring: {name}: failed: {error}");
                failed.push(name);
                if stops_the_run(&error) {
                    stopped_by = Some(name);
                }
            }
        }
    }
    let dir = out.root().display();
    if let Some(name) = stopped_by {
        return Err(CliError::other(format!(
            "stopped after {name} failed, since the other endpoints would fail the same way; \
             {} of {total} endpoints synced into {dir}, not attempted: {}",
            total - failed.len() - skipped.len(),
            if skipped.is_empty() {
                "none".to_owned()
            } else {
                skipped.join(", ")
            }
        )));
    }
    if !failed.is_empty() {
        return Err(CliError::other(format!(
            "{} of {total} endpoints failed ({}); their files were left as they were, \
             the others are synced into {dir}",
            failed.len(),
            failed.join(", ")
        )));
    }
    if !quiet {
        let _ = writeln!(
            stderr,
            "ouraring: synced {} into {dir}",
            endpoint_count(total)
        );
    }
    Ok(())
}

/// "1 endpoint", "2 endpoints".
fn endpoint_count(n: usize) -> String {
    if n == 1 {
        "1 endpoint".to_owned()
    } else {
        format!("{n} endpoints")
    }
}

fn stops_the_run(error: &CliError) -> bool {
    matches!(
        error,
        CliError::Oura(
            ouraring::Error::RateLimited { .. }
                | ouraring::Error::ReauthRequired { .. }
                | ouraring::Error::Unauthorized { .. }
        )
    )
}

async fn sync_target(
    client: &Client,
    out: &OutDir,
    target: Target,
    fetch: &Fetch,
    sandbox: bool,
) -> Result<Summary, CliError> {
    let path = usercollection_path(target.name(), sandbox);
    match fetch {
        Fetch::Days { start, end } => {
            let query = [
                ("start_date", start.to_string()),
                ("end_date", end.to_string()),
            ];
            sync_documents(client, out, target, &path, &query).await
        }
        Fetch::Everything => sync_documents(client, out, target, &path, &[]).await,
        Fetch::Windows(windows) => sync_samples(client, out, target, &path, windows).await,
    }
}

async fn sync_documents(
    client: &Client,
    out: &OutDir,
    target: Target,
    path: &str,
    query: &[(&str, String)],
) -> Result<Summary, CliError> {
    let query: Vec<(&str, &str)> = query.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let mut fetched = Vec::new();
    let mut pages = client.raw().list_as::<Json>(path, &query);
    while let Some(page) = pages.next_page().await? {
        for item in page.into_items() {
            fetched.push(
                Document::from_fetched(&item, target.day_field())
                    .map_err(|reason| invalid_response(target, &reason))?,
            );
        }
    }
    let file = out.collection_file(target.name());
    let text = store::read_text(&file)?;
    let existed = text.is_some();
    let stored = merge::parse_documents(text.as_deref().unwrap_or(""), target.day_field())
        .map_err(|e| corrupt(&file, &e))?;
    let (merged, counts) = merge::merge_documents(stored, fetched);
    if counts.changed() || !existed {
        store::write_atomically(&file, &merge::render_documents(&merged))?;
    }
    Ok(Summary::Documents(counts))
}

/// Fetches one window at a time and writes its days before the next, so
/// memory holds one window's samples and an interrupted backfill keeps the
/// windows it finished.
async fn sync_samples(
    client: &Client,
    out: &OutDir,
    target: Target,
    path: &str,
    windows: &[DateTimeRange],
) -> Result<Summary, CliError> {
    let keyed = target.sample_keyed_by_source();
    let mut counts = SampleCounts::default();
    for window in windows {
        let owned = crate::plan::window_query(window);
        let query: Vec<(&str, &str)> = owned.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let mut buckets = Buckets::default();
        let mut pages = client.raw().list_as::<Json>(path, &query);
        while let Some(page) = pages.next_page().await? {
            for item in page.into_items() {
                let sample = Sample::from_fetched(&item, keyed)
                    .map_err(|reason| invalid_response(target, &reason))?;
                // Oura includes both bounds, so the sample on the instant
                // two windows share comes in both; it belongs to the later.
                if window.contains(&sample.at()) {
                    buckets.add(sample);
                }
            }
        }
        counts.fetched += buckets.len();
        // Merge every day of the window before writing any, so that a
        // corrupt day file fails the window without a partial write.
        let mut writes = Vec::new();
        for (day, fetched) in buckets.into_days() {
            let file = out.day_file(target.name(), day);
            let text = store::read_text(&file)?;
            let existed = text.is_some();
            let stored = merge::parse_samples(text.as_deref().unwrap_or(""), keyed)
                .map_err(|e| corrupt(&file, &e))?;
            let (merged, day_counts) = merge::merge_day(stored, fetched, window);
            counts.new += day_counts.new;
            counts.updated += day_counts.updated;
            counts.removed += day_counts.removed;
            if day_counts.changed() || !existed {
                writes.push((file, merge::render_samples(&merged)));
            }
        }
        if !writes.is_empty() {
            out.create_series_dir(target.name())?;
        }
        for (file, bytes) in writes {
            store::write_atomically(&file, &bytes)?;
            counts.files_written += 1;
        }
    }
    // The directory marks the series as synced, even when Oura had nothing.
    out.create_series_dir(target.name())?;
    Ok(Summary::Samples(counts))
}

fn invalid_response(target: Target, reason: &str) -> CliError {
    CliError::other(format!(
        "Oura sent {reason} for {}; nothing was written for it, report this if it persists",
        target.name()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_counts_endpoints_in_the_singular_and_plural() {
        assert_eq!(endpoint_count(1), "1 endpoint");
        assert_eq!(endpoint_count(2), "2 endpoints");
        assert_eq!(endpoint_count(0), "0 endpoints");
    }
}

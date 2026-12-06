//! The verify report: its types, its Markdown form and its verdict.
//!
//! Every field is a count, a boolean, a name from this program (endpoint
//! names from `ouraring::ENDPOINTS`, enum type names), an argument of the
//! command, or one of the types of [`super::safe`] and [`super::decode`].
//! There is deliberately no `String` field: nothing from a response can be
//! put into the report except through those types' vetting constructors.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

use jiff::civil::Date;
use serde::{Serialize, Serializer};

use super::decode::Category;
use super::safe::{EnumValue, JsonType, SafePath};

#[derive(Debug, Serialize)]
pub struct Report {
    pub command: &'static str,
    pub version: &'static str,
    pub sandbox: bool,
    #[serde(serialize_with = "display")]
    pub since: Date,
    #[serde(serialize_with = "display")]
    pub until: Date,
    /// Requests made (one the client retried after a rate limit counts once).
    pub requests: u64,
    pub endpoints: Vec<EndpointReport>,
    pub probes: Probes,
    /// Set when the run stopped before every endpoint and probe was done.
    pub stopped: Option<Stopped>,
    pub verdict: Verdict,
}

fn display<T: fmt::Display, S: Serializer>(value: &T, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(value)
}

#[derive(Debug, Serialize)]
pub struct Stopped {
    pub endpoint: &'static str,
    pub error: ErrorKind,
    pub not_attempted: Vec<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct EndpointReport {
    pub endpoint: &'static str,
    pub status: Status,
    pub requests: u64,
    pub pages: u64,
    pub pages_with_next_token: u64,
    #[serde(flatten)]
    pub findings: Findings,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Status {
    Checked,
    Failed { error: ErrorKind },
    NotInTheSandbox,
}

/// What an endpoint's documents showed.
#[derive(Debug, Default, Serialize)]
pub struct Findings {
    pub documents: u64,
    pub decoded: u64,
    pub decode_failures: Vec<DecodeFailure>,
    pub unknown_fields: Vec<UnknownField>,
    /// Fields outside the spec that Oura is known to send
    /// ([`KNOWN_BEYOND_SPEC`]); they land in `extra()` as well, but are
    /// expected, so they do not fail the verdict.
    pub known_fields: Vec<KnownField>,
    pub unknown_enum_values: Vec<UnknownEnum>,
    /// Every JSON path seen, with how often it was set.
    pub fields: Vec<FieldReport>,
}

/// Fields that spec 1.43 does not list but Oura sends, by endpoint and
/// top-level path, with the evidence. The models keep them in `extra()`
/// (the CLAUDE.md rule: no field without the spec), so verify reports them
/// apart from the unknown fields instead of failing every real run.
pub const KNOWN_BEYOND_SPEC: &[(&str, &str, &str)] = &[
    (
        "heartrate",
        "producer_timestamp",
        "sandbox (null, 2026-12-05) and production (2026-12-06)",
    ),
    (
        "ring_battery_level",
        "producer_timestamp",
        "sandbox (null, 2026-12-05)",
    ),
];

impl Findings {
    pub fn disagrees(&self) -> bool {
        !self.decode_failures.is_empty()
            || !self.unknown_fields.is_empty()
            || !self.unknown_enum_values.is_empty()
    }

    /// Moves the fields of [`KNOWN_BEYOND_SPEC`] for `endpoint` from
    /// `unknown_fields` to `known_fields`.
    pub fn set_aside_known_fields(&mut self, endpoint: &str) {
        let (known, unknown): (Vec<_>, Vec<_>) = std::mem::take(&mut self.unknown_fields)
            .into_iter()
            .partition(|field| known_evidence(endpoint, &field.path).is_some());
        self.unknown_fields = unknown;
        self.known_fields = known
            .into_iter()
            .filter_map(|field| {
                Some(KnownField {
                    evidence: known_evidence(endpoint, &field.path)?,
                    path: field.path,
                    types: field.types,
                    count: field.count,
                })
            })
            .collect();
    }
}

fn known_evidence(endpoint: &str, path: &SafePath) -> Option<&'static str> {
    let path = path.to_string();
    KNOWN_BEYOND_SPEC
        .iter()
        .find(|(name, field, _)| *name == endpoint && *field == path)
        .map(|(_, _, evidence)| *evidence)
}

/// A field of [`KNOWN_BEYOND_SPEC`] that was seen.
#[derive(Debug, Serialize)]
pub struct KnownField {
    pub path: SafePath,
    pub types: BTreeMap<JsonType, u64>,
    pub count: u64,
    pub evidence: &'static str,
}

#[derive(Debug, Serialize)]
pub struct DecodeFailure {
    pub path: SafePath,
    pub category: Category,
    pub count: u64,
}

#[derive(Debug, Serialize)]
pub struct UnknownField {
    pub path: SafePath,
    pub types: BTreeMap<JsonType, u64>,
    pub count: u64,
}

#[derive(Debug, Serialize)]
pub struct UnknownEnum {
    pub path: SafePath,
    pub enum_type: &'static str,
    pub value: EnumValue,
    pub count: u64,
}

#[derive(Debug, Serialize)]
pub struct FieldReport {
    pub path: SafePath,
    /// False for unknown fields and everything inside them.
    pub in_model: bool,
    /// Set to something other than `null`.
    pub present: u64,
    pub null: u64,
    /// Missing from an object that was there; not counted for array elements.
    pub absent: Option<u64>,
    pub types: BTreeMap<JsonType, u64>,
    pub model: FieldModel,
}

impl FieldReport {
    fn never_set(&self) -> bool {
        self.present == 0
    }

    fn sometimes_unset(&self) -> bool {
        self.present > 0 && (self.null > 0 || self.absent.unwrap_or(0) > 0)
    }

    fn optional_but_always_set(&self) -> bool {
        self.model.accepts_absent == Some(true) || self.model.accepts_null == Some(true)
    }

    fn float_with_only_integers(&self) -> bool {
        self.model.number == Some(JsonType::Float)
            && self.types.contains_key(&JsonType::Integer)
            && !self.types.contains_key(&JsonType::Float)
    }
}

/// What the model says about a field, asked only where it is informative.
#[derive(Debug, Default, Serialize)]
pub struct FieldModel {
    /// `integer` for an `i64` field, `float` for an `f64` field.
    pub number: Option<JsonType>,
    /// For a field that was always set: whether the model also decodes the
    /// document without it.
    pub accepts_absent: Option<bool>,
    /// For a field that was always set: whether the model accepts `null`.
    pub accepts_null: Option<bool>,
}

/// Why a request failed, without Oura's message (which may quote input).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ErrorKind {
    RateLimited {
        retry_after_seconds: Option<u64>,
    },
    NotLoggedIn,
    LoginRejected,
    /// HTTP 401 naming a scope the login lacks. The scope's name is API
    /// vocabulary, kept only if it is token-shaped.
    MissingScope {
        scope: Option<EnumValue>,
    },
    Forbidden,
    NotFound,
    BadRequest,
    Validation,
    Http {
        status: u16,
    },
    Network,
    InvalidResponse,
    InvalidArgument,
    Other,
}

impl ErrorKind {
    pub fn of(error: &ouraring::Error) -> Self {
        use ouraring::Error as E;
        match error {
            E::RateLimited { retry_after, .. } => Self::RateLimited {
                retry_after_seconds: retry_after.map(|d| d.as_secs()),
            },
            E::ReauthRequired { .. } | E::TokenSource { .. } | E::TokenStore { .. } => {
                Self::NotLoggedIn
            }
            // OAuth: the token endpoint refused to refresh the login.
            E::Unauthorized { .. } | E::OAuth { .. } => Self::LoginRejected,
            E::InsufficientScope { scope, .. } => Self::MissingScope {
                scope: scope.as_ref().map(|s| EnumValue::vet(s.as_str())),
            },
            E::Forbidden { .. } => Self::Forbidden,
            E::NotFound { .. } => Self::NotFound,
            E::BadRequest { .. } => Self::BadRequest,
            E::Validation { .. } => Self::Validation,
            E::Api { status, .. } => Self::Http { status: *status },
            E::Transport { .. } => Self::Network,
            E::Decode { .. } | E::InvalidResponse { .. } => Self::InvalidResponse,
            E::InvalidArgument { .. } => Self::InvalidArgument,
            _ => Self::Other,
        }
    }

    /// Whether every later request would fail the same way. A missing scope
    /// does not: other endpoints need other scopes.
    pub fn stops_the_run(&self) -> bool {
        matches!(
            self,
            Self::RateLimited { .. } | Self::NotLoggedIn | Self::LoginRejected
        )
    }
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RateLimited {
                retry_after_seconds: Some(seconds),
            } => write!(f, "rate limited (HTTP 429, retry after {seconds}s)"),
            Self::RateLimited { .. } => f.write_str("rate limited (HTTP 429)"),
            Self::NotLoggedIn => f.write_str(
                "not logged in, or the login has expired or cannot be read; run `ouraring login`",
            ),
            Self::LoginRejected => {
                f.write_str("the login was rejected (HTTP 401); run `ouraring login`")
            }
            Self::MissingScope { scope: Some(scope) } => write!(
                f,
                "the login lacks the {scope} scope (HTTP 401); log in again granting it"
            ),
            Self::MissingScope { scope: None } => f.write_str(
                "the login lacks a scope this endpoint needs (HTTP 401); log in again granting it",
            ),
            Self::Forbidden => f.write_str(
                "HTTP 403: the login lacks the scope for this data, or the membership has expired",
            ),
            Self::NotFound => f.write_str("HTTP 404"),
            Self::BadRequest => f.write_str("HTTP 400: the request parameters were rejected"),
            Self::Validation => f.write_str("HTTP 422: the request did not validate"),
            Self::Http { status } => write!(f, "HTTP {status}"),
            Self::Network => f.write_str("the API could not be reached"),
            Self::InvalidResponse => f.write_str("the response was not a valid list or object"),
            Self::InvalidArgument => {
                f.write_str("the request could not be built (an ID with unusual characters)")
            }
            Self::Other => f.write_str("the request failed"),
        }
    }
}

#[derive(Debug, Default, Serialize)]
pub struct Probes {
    /// One per daily collection that had a document in the range.
    pub end_date: Vec<Probe<EndDate>>,
    pub end_datetime: Option<Probe<EndDatetime>>,
    pub window_boundaries: Vec<WindowBoundaries>,
    pub stability: Option<Probe<Stability>>,
    pub get_by_id: Vec<GetById>,
}

/// A probe's endpoint and result.
#[derive(Debug, Serialize)]
pub struct Probe<T> {
    pub endpoint: &'static str,
    #[serde(flatten)]
    pub result: ProbeResult<T>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ProbeResult<T> {
    Done(T),
    Failed { error: ErrorKind },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Bound {
    Inclusive,
    Exclusive,
    /// `start_date` excluded and `end_date` included: the endpoint answers as
    /// if its days were shifted by one (production's `daily_activity` and
    /// `sleep`, 2026-12-06).
    Shifted,
    Inconclusive,
}

impl fmt::Display for Bound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Inclusive => "inclusive",
            Self::Exclusive => "exclusive",
            Self::Shifted => "shifted by one day",
            Self::Inconclusive => "inconclusive",
        })
    }
}

/// `start_date=d&end_date=d` against `start_date=d&end_date=d+1`, for a day
/// `d` that has a document.
#[derive(Debug, Serialize)]
pub struct EndDate {
    pub one_day_documents: u64,
    pub one_day_has_d: bool,
    pub two_day_documents: u64,
    pub two_day_has_d: bool,
    pub two_day_has_d_plus_1: bool,
    pub end_date: Bound,
}

impl EndDate {
    pub fn new(
        one_day_documents: u64,
        one_day_has_d: bool,
        two_day_documents: u64,
        two_day_has_d: bool,
        two_day_has_d_plus_1: bool,
    ) -> Self {
        let end_date = match (one_day_has_d, two_day_has_d, two_day_has_d_plus_1) {
            (true, _, _) => Bound::Inclusive,
            (false, true, _) => Bound::Exclusive,
            // Day d has a document, yet neither request returned it, while
            // [d, d+1] returned day d+1.
            (false, false, true) => Bound::Shifted,
            (false, false, false) => Bound::Inconclusive,
        };
        Self {
            one_day_documents,
            one_day_has_d,
            two_day_documents,
            two_day_has_d,
            two_day_has_d_plus_1,
            end_date,
        }
    }
}

/// For a sample at instant `t`: `[t - 1h, t]` and `[t, t + 1h]`.
#[derive(Debug, Serialize)]
pub struct EndDatetime {
    pub before_samples: u64,
    pub before_has_t: bool,
    pub after_samples: u64,
    pub after_has_t: bool,
    pub end_datetime: Bound,
    pub start_datetime: Bound,
}

impl EndDatetime {
    pub fn new(
        before_samples: u64,
        before_has_t: bool,
        after_samples: u64,
        after_has_t: bool,
    ) -> Self {
        let bound = |has_t: bool, other_has_t: bool| match (has_t, other_has_t) {
            (true, _) => Bound::Inclusive,
            // The sample exists (the other side returned it), so this side
            // left it out.
            (false, true) => Bound::Exclusive,
            (false, false) => Bound::Inconclusive,
        };
        Self {
            before_samples,
            before_has_t,
            after_samples,
            after_has_t,
            end_datetime: bound(before_has_t, after_has_t),
            start_datetime: bound(after_has_t, before_has_t),
        }
    }
}

/// Samples exactly on the instant shared by two adjacent 30-day windows.
#[derive(Debug, Default, Serialize)]
pub struct WindowBoundaries {
    pub endpoint: &'static str,
    pub boundaries: u64,
    /// Samples on a boundary returned by the earlier window (as its end).
    pub at_end_of_window: u64,
    /// Samples on a boundary returned by the later window (as its start).
    pub at_start_of_window: u64,
    /// Samples returned by both windows (counted once in the findings).
    pub duplicates: u64,
}

/// The same 2-day window fetched twice.
#[derive(Debug, Serialize)]
pub struct Stability {
    pub first_samples: u64,
    pub second_samples: u64,
    pub only_in_first: u64,
    pub only_in_second: u64,
    /// Same timestamp and source, different content.
    pub changed: u64,
}

#[derive(Debug, Serialize)]
pub struct GetById {
    pub endpoint: &'static str,
    #[serde(flatten)]
    pub result: ProbeResult<Fetched>,
}

#[derive(Debug, Serialize)]
pub struct Fetched {
    pub decodes: bool,
    /// Whether it decodes to the same value as the listed document.
    pub equals_listed: Option<bool>,
    /// Paths whose JSON differs from the listed document (at most
    /// [`MAX_DIFFERING_PATHS`]).
    pub differing_paths: Vec<SafePath>,
}

pub const MAX_DIFFERING_PATHS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Everything was checked and every document fits its model.
    Match,
    /// Some document does not fit its model.
    Mismatch,
    /// Nothing disagrees, but not everything could be checked.
    Incomplete,
}

impl Report {
    pub fn verdict_of(endpoints: &[EndpointReport], probes: &Probes, stopped: bool) -> Verdict {
        let get_by_id_fails = probes
            .get_by_id
            .iter()
            .any(|probe| matches!(&probe.result, ProbeResult::Done(f) if !f.decodes));
        if get_by_id_fails || endpoints.iter().any(|e| e.findings.disagrees()) {
            return Verdict::Mismatch;
        }
        let failed = endpoints
            .iter()
            .any(|e| matches!(e.status, Status::Failed { .. }));
        if stopped || failed {
            Verdict::Incomplete
        } else {
            Verdict::Match
        }
    }

    /// The report as Markdown, ending with the verdict line.
    pub fn markdown(&self) -> String {
        let mut out = String::new();
        let _ = self.write_markdown(&mut out);
        out
    }

    fn write_markdown(&self, out: &mut String) -> fmt::Result {
        writeln!(out, "# ouraring verify")?;
        writeln!(out)?;
        writeln!(
            out,
            "ouraring-cli {}, {}, {} to {}, {} endpoints, {} requests.",
            self.version,
            if self.sandbox {
                "Oura sandbox"
            } else {
                "Oura API"
            },
            self.since,
            self.until,
            self.endpoints.len(),
            self.requests
        )?;
        if let Some(stopped) = &self.stopped {
            writeln!(out)?;
            writeln!(
                out,
                "**Stopped** at {}: {}. Not attempted: {}. Rerun later with \
                 `--endpoints {}`.",
                stopped.endpoint,
                stopped.error,
                list_or_none(&stopped.not_attempted),
                rerun_list(stopped)
            )?;
        }
        writeln!(out)?;
        writeln!(out, "## Endpoints")?;
        writeln!(out)?;
        for endpoint in &self.endpoints {
            write_endpoint(out, endpoint)?;
        }
        writeln!(out)?;
        writeln!(out, "## Probes")?;
        writeln!(out)?;
        if self.stopped.is_some() {
            writeln!(out, "- The run stopped before every probe ran (see above).")?;
        }
        self.write_probes(out)?;
        writeln!(out)?;
        writeln!(out, "## Field statistics")?;
        writeln!(out)?;
        writeln!(
            out,
            "Informational: how often the model's fields were set (the JSON report \
             has every path)."
        )?;
        writeln!(out)?;
        for endpoint in &self.endpoints {
            write_field_statistics(out, endpoint)?;
        }
        writeln!(out)?;
        writeln!(out, "{}", self.verdict_line())
    }

    fn write_probes(&self, out: &mut String) -> fmt::Result {
        let probes = &self.probes;
        if probes.end_date.is_empty() {
            writeln!(
                out,
                "- end_date: not probed (no daily collection had a document in the range)"
            )?;
        }
        for probe in &probes.end_date {
            match probe {
                Probe {
                    endpoint,
                    result: ProbeResult::Done(p),
                } => writeln!(
                    out,
                    "- end_date is **{}** ({endpoint}, for a day d with data): \
                     [d, d] returned {} documents (day d: {}); [d, d+1] returned {} \
                     (day d: {}, day d+1: {})",
                    p.end_date,
                    p.one_day_documents,
                    yes_no(p.one_day_has_d),
                    p.two_day_documents,
                    yes_no(p.two_day_has_d),
                    yes_no(p.two_day_has_d_plus_1)
                )?,
                Probe {
                    endpoint,
                    result: ProbeResult::Failed { error },
                } => writeln!(out, "- end_date ({endpoint}): failed: {error}")?,
            }
        }
        match &probes.end_datetime {
            Some(Probe {
                endpoint,
                result: ProbeResult::Done(p),
            }) => writeln!(
                out,
                "- end_datetime is **{}**, start_datetime is **{}** ({endpoint}, for a \
                 sample at t): [t-1h, t] returned {} samples (t: {}); [t, t+1h] \
                 returned {} (t: {})",
                p.end_datetime,
                p.start_datetime,
                p.before_samples,
                yes_no(p.before_has_t),
                p.after_samples,
                yes_no(p.after_has_t)
            )?,
            Some(Probe {
                endpoint,
                result: ProbeResult::Failed { error },
            }) => writeln!(out, "- end_datetime ({endpoint}): failed: {error}")?,
            None => writeln!(
                out,
                "- end_datetime: not probed (heartrate not checked or had no sample)"
            )?,
        }
        for b in probes.window_boundaries.iter().filter(|b| b.boundaries > 0) {
            writeln!(
                out,
                "- {} window boundaries: {} shared boundaries, {} samples on one as \
                 the end of a window, {} as the start, {} returned by both",
                b.endpoint, b.boundaries, b.at_end_of_window, b.at_start_of_window, b.duplicates
            )?;
        }
        let paged: Vec<String> = self
            .endpoints
            .iter()
            .filter(|e| e.pages_with_next_token > 0)
            .map(|e| {
                format!(
                    "{} ({} of {} pages)",
                    e.endpoint, e.pages_with_next_token, e.pages
                )
            })
            .collect();
        writeln!(
            out,
            "- Pagination: next_token returned by {}",
            if paged.is_empty() {
                "no endpoint".to_owned()
            } else {
                paged.join(", ")
            }
        )?;
        for endpoint in self
            .endpoints
            .iter()
            .filter(|e| matches!(e.endpoint, "heartrate" | "ring_battery_level"))
            .filter(|e| e.status == Status::Checked)
        {
            let count = |name: &str| {
                endpoint
                    .findings
                    .fields
                    .iter()
                    .find(|f| f.path == SafePath::root().key(name))
                    .map_or((0, 0), |f| (f.present, f.null))
            };
            let (unix, unix_null) = count("timestamp_unix");
            let (producer, producer_null) = count("producer_timestamp");
            writeln!(
                out,
                "- {}: timestamp_unix set in {unix} of {} samples (null in {unix_null}); \
                 producer_timestamp set in {producer} (null in {producer_null})",
                endpoint.endpoint, endpoint.findings.documents
            )?;
        }
        match &probes.stability {
            Some(Probe {
                endpoint,
                result: ProbeResult::Done(s),
            }) => writeln!(
                out,
                "- Stability ({endpoint}, one 2-day window fetched twice): {} then {} \
                 samples; {} only in the first, {} only in the second, {} changed",
                s.first_samples, s.second_samples, s.only_in_first, s.only_in_second, s.changed
            )?,
            Some(Probe {
                endpoint,
                result: ProbeResult::Failed { error },
            }) => writeln!(out, "- Stability ({endpoint}): failed: {error}")?,
            None => writeln!(
                out,
                "- Stability: not probed (heartrate not checked or had no sample)"
            )?,
        }
        if probes.get_by_id.is_empty() {
            writeln!(
                out,
                "- get-by-ID: not probed (no collection had a document)"
            )?;
        }
        // Endpoints with the same outcome share a line.
        let mut outcomes: Vec<(String, Vec<&str>)> = Vec::new();
        for probe in &probes.get_by_id {
            let outcome = match &probe.result {
                ProbeResult::Done(f) => {
                    let equal = match f.equals_listed {
                        Some(true) => "equals the listed document".to_owned(),
                        Some(false) => format!(
                            "differs from the listed document at {}",
                            paths(&f.differing_paths)
                        ),
                        None => "cannot be compared with the listed document".to_owned(),
                    };
                    let decodes = if f.decodes {
                        "decodes"
                    } else {
                        "**does not decode**"
                    };
                    format!("{decodes}, {equal}")
                }
                ProbeResult::Failed { error } => format!("failed: {error}"),
            };
            match outcomes.iter_mut().find(|(o, _)| *o == outcome) {
                Some((_, names)) => names.push(probe.endpoint),
                None => outcomes.push((outcome, vec![probe.endpoint])),
            }
        }
        for (outcome, names) in outcomes {
            writeln!(out, "- get-by-ID of {}: {outcome}", names.join(", "))?;
        }
        if let Some(info) = self
            .endpoints
            .iter()
            .find(|e| e.endpoint == "personal_info" && e.status == Status::Checked)
        {
            writeln!(
                out,
                "- personal_info: {}; keys: {}",
                if info.findings.decoded == 1 {
                    "decodes"
                } else {
                    "**does not decode**"
                },
                personal_info_keys(info)
            )?;
        }
        Ok(())
    }

    pub fn verdict_line(&self) -> String {
        match self.verdict {
            Verdict::Match => {
                "Verdict: MATCH: every document fits its model (exit status 0)".to_owned()
            }
            Verdict::Mismatch => {
                let names: Vec<&str> = self
                    .endpoints
                    .iter()
                    .filter(|e| e.findings.disagrees())
                    .map(|e| e.endpoint)
                    .chain(
                        self.probes
                            .get_by_id
                            .iter()
                            .filter(|p| matches!(&p.result, ProbeResult::Done(f) if !f.decodes))
                            .map(|p| p.endpoint),
                    )
                    .collect();
                format!(
                    "Verdict: MISMATCH: the models disagree with the responses of {}{} \
                     (exit status 1)",
                    names.join(", "),
                    if self.stopped.is_some() {
                        "; the run is incomplete"
                    } else {
                        ""
                    }
                )
            }
            Verdict::Incomplete => "Verdict: INCOMPLETE: nothing disagrees so far, but not \
                                    every endpoint was checked (exit status 1)"
                .to_owned(),
        }
    }
}

fn rerun_list(stopped: &Stopped) -> String {
    let mut names = vec![stopped.endpoint];
    names.extend(&stopped.not_attempted);
    names.join(",")
}

fn list_or_none(names: &[&str]) -> String {
    if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    }
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn paths(paths: &[SafePath]) -> String {
    paths
        .iter()
        .map(|p| format!("`{p}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn types(types: &BTreeMap<JsonType, u64>) -> String {
    types
        .iter()
        .map(|(t, n)| format!("{t} ×{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// One bullet per endpoint, with a sub-bullet per finding.
fn write_endpoint(out: &mut String, e: &EndpointReport) -> fmt::Result {
    let f = &e.findings;
    let requests = plural(e.requests, "request", "requests");
    let documents = plural(f.documents, "document", "documents");
    match &e.status {
        Status::NotInTheSandbox => {
            return writeln!(out, "- {}: not in the sandbox, not checked", e.endpoint);
        }
        Status::Failed { error } => writeln!(
            out,
            "- {}: **failed** after {requests}: {error} ({documents} seen before)",
            e.endpoint
        )?,
        Status::Checked => {
            let decoded = if f.decoded == f.documents {
                "all decode".to_owned()
            } else {
                format!("**{} do not decode**", f.documents - f.decoded)
            };
            let unknown_fields = match f.unknown_fields.len() as u64 {
                0 => "no unknown fields".to_owned(),
                n => format!("**{}**", plural(n, "unknown field", "unknown fields")),
            };
            let unknown_enums = match f.unknown_enum_values.len() as u64 {
                0 => "no unknown enum values".to_owned(),
                n => format!(
                    "**{}**",
                    plural(n, "unknown enum value", "unknown enum values")
                ),
            };
            writeln!(
                out,
                "- {}: {documents} in {requests}, {decoded}, {unknown_fields}, {unknown_enums}",
                e.endpoint
            )?;
        }
    }
    for failure in &f.decode_failures {
        writeln!(
            out,
            "  - decode failure at `{}`: {} (×{})",
            failure.path, failure.category, failure.count
        )?;
    }
    for field in &f.unknown_fields {
        writeln!(
            out,
            "  - unknown field `{}` ({}), in {}",
            field.path,
            types(&field.types),
            plural(field.count, "document", "documents")
        )?;
    }
    for value in &f.unknown_enum_values {
        writeln!(
            out,
            "  - unknown {} value at `{}`: {} (×{})",
            value.enum_type, value.path, value.value, value.count
        )?;
    }
    for field in &f.known_fields {
        writeln!(
            out,
            "  - known field outside the spec `{}` ({}), in {} (seen before: {})",
            field.path,
            types(&field.types),
            plural(field.count, "document", "documents"),
            field.evidence
        )?;
    }
    Ok(())
}

/// What the presence counts say about the model's fields, for one endpoint.
fn write_field_statistics(out: &mut String, e: &EndpointReport) -> fmt::Result {
    let fields: Vec<&FieldReport> = e
        .findings
        .fields
        .iter()
        .filter(|x| x.in_model && !x.path.is_element())
        .collect();
    let mut lines = Vec::new();
    let optional: Vec<SafePath> = fields
        .iter()
        .filter(|x| x.optional_but_always_set())
        .map(|x| x.path.clone())
        .collect();
    if !optional.is_empty() {
        lines.push(format!(
            "always set, but the model accepts null or absence: {}",
            paths(&optional)
        ));
    }
    let never: Vec<String> = fields
        .iter()
        .filter(|x| x.never_set())
        .map(|x| {
            format!(
                "`{}` (null {}, absent {})",
                x.path,
                x.null,
                x.absent.unwrap_or(0)
            )
        })
        .collect();
    if !never.is_empty() {
        lines.push(format!("never set: {}", never.join(", ")));
    }
    let sometimes: Vec<String> = fields
        .iter()
        .filter(|x| x.sometimes_unset())
        .map(|x| {
            format!(
                "`{}` (set {}, null {}, absent {})",
                x.path,
                x.present,
                x.null,
                x.absent.unwrap_or(0)
            )
        })
        .collect();
    if !sometimes.is_empty() {
        lines.push(format!(
            "sometimes null or absent: {}",
            sometimes.join(", ")
        ));
    }
    let floats: Vec<SafePath> = e
        .findings
        .fields
        .iter()
        .filter(|x| x.in_model && x.float_with_only_integers())
        .map(|x| x.path.clone())
        .collect();
    if !floats.is_empty() {
        lines.push(format!(
            "`f64` in the model, only integers seen: {}",
            paths(&floats)
        ));
    }
    if lines.is_empty() {
        return Ok(());
    }
    writeln!(out, "- {}:", e.endpoint)?;
    for line in lines {
        writeln!(out, "  - {line}")?;
    }
    Ok(())
}

/// The keys of `personal_info` and whether each was set, never their values.
fn personal_info_keys(e: &EndpointReport) -> String {
    let keys: Vec<String> = e
        .findings
        .fields
        .iter()
        .filter(|x| x.path.parent() == Some(SafePath::root()))
        .map(|x| {
            let state = if x.present > 0 { "set" } else { "null" };
            format!("`{}` {state}", x.path)
        })
        .collect();
    if keys.is_empty() {
        "none".to_owned()
    } else {
        keys.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn endpoint(status: Status, findings: Findings) -> EndpointReport {
        EndpointReport {
            endpoint: "daily_sleep",
            status,
            requests: 1,
            pages: 1,
            pages_with_next_token: 0,
            findings,
        }
    }

    fn failing_findings() -> Findings {
        Findings {
            documents: 1,
            decode_failures: vec![DecodeFailure {
                path: SafePath::root().key("score"),
                category: Category::NullNotAllowed,
                count: 1,
            }],
            ..Findings::default()
        }
    }

    #[test]
    fn verdicts() {
        let probes = Probes::default();
        let clean = || endpoint(Status::Checked, Findings::default());
        assert_eq!(
            Report::verdict_of(&[clean()], &probes, false),
            Verdict::Match
        );
        assert_eq!(
            Report::verdict_of(&[clean()], &probes, true),
            Verdict::Incomplete
        );
        let failed = endpoint(
            Status::Failed {
                error: ErrorKind::Forbidden,
            },
            Findings::default(),
        );
        assert_eq!(
            Report::verdict_of(&[clean(), failed], &probes, false),
            Verdict::Incomplete
        );
        let mismatch = endpoint(Status::Checked, failing_findings());
        assert_eq!(
            Report::verdict_of(&[mismatch], &probes, true),
            Verdict::Mismatch
        );
        let probes = Probes {
            get_by_id: vec![GetById {
                endpoint: "tag",
                result: ProbeResult::Done(Fetched {
                    decodes: false,
                    equals_listed: None,
                    differing_paths: Vec::new(),
                }),
            }],
            ..Probes::default()
        };
        assert_eq!(
            Report::verdict_of(&[clean()], &probes, false),
            Verdict::Mismatch
        );
    }

    #[test]
    fn only_rate_limits_and_login_problems_stop_the_run() {
        let stopping = [
            ErrorKind::RateLimited {
                retry_after_seconds: None,
            },
            ErrorKind::NotLoggedIn,
            ErrorKind::LoginRejected,
        ];
        assert!(stopping.iter().all(|e| e.stops_the_run()));
        let continuing = [
            ErrorKind::MissingScope {
                scope: Some(EnumValue::vet("stress")),
            },
            ErrorKind::MissingScope { scope: None },
            ErrorKind::Forbidden,
            ErrorKind::NotFound,
            ErrorKind::Http { status: 500 },
            ErrorKind::Network,
            ErrorKind::InvalidResponse,
        ];
        assert!(continuing.iter().all(|e| !e.stops_the_run()));
    }

    #[test]
    fn bound_probes_need_the_value_on_one_side() {
        assert_eq!(
            EndDate::new(1, true, 2, true, true).end_date,
            Bound::Inclusive
        );
        assert_eq!(
            EndDate::new(0, false, 1, true, false).end_date,
            Bound::Exclusive
        );
        assert_eq!(
            EndDate::new(0, false, 1, false, true).end_date,
            Bound::Shifted
        );
        assert_eq!(
            EndDate::new(0, false, 0, false, false).end_date,
            Bound::Inconclusive
        );
        let both = EndDatetime::new(1, true, 1, true);
        assert_eq!(
            (both.end_datetime, both.start_datetime),
            (Bound::Inclusive, Bound::Inclusive)
        );
        let half_open = EndDatetime::new(0, false, 1, true);
        assert_eq!(
            (half_open.end_datetime, half_open.start_datetime),
            (Bound::Exclusive, Bound::Inclusive)
        );
        let neither = EndDatetime::new(1, false, 0, false);
        assert_eq!(neither.end_datetime, Bound::Inconclusive);
    }

    #[test]
    fn a_finding_free_endpoint_is_one_line() {
        let clean = Findings {
            documents: 412,
            decoded: 412,
            ..Findings::default()
        };
        let mut out = String::new();
        write_endpoint(&mut out, &endpoint(Status::Checked, clean)).unwrap();
        assert_eq!(
            out,
            "- daily_sleep: 412 documents in 1 request, all decode, no unknown fields, no \
             unknown enum values\n"
        );
        let mut out = String::new();
        write_endpoint(&mut out, &endpoint(Status::Checked, failing_findings())).unwrap();
        assert_eq!(
            out,
            "- daily_sleep: 1 document in 1 request, **1 do not decode**, no unknown fields, no \
             unknown enum values\n  - decode failure at `score`: null where a value is required \
             (×1)\n"
        );
    }
}

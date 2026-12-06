//! Merging fetched documents and samples into what is stored. Pure: works
//! on file contents and JSON values, never on the disk.
//!
//! Stored lines are kept byte for byte; a fetched document or sample is
//! written as compact JSON with sorted keys and every number spelled as Oura
//! sent it (see [`Json`]), so a document that Oura sends again unchanged
//! produces the same line and the file does not change.
//!
//! Lines are compared as bytes. A line written by ouraring 0.3, which wrote
//! numbers as `serde_json::Value` spells them (`1.10` as `1.1`), differs
//! from Oura's spelling only where the two spellings differ; such a document
//! is replaced by Oura's spelling the next time it is fetched (counted as
//! updated), and is unchanged from then on. Nothing here compares numbers:
//! documents are keyed and sorted by their `id` and day field, samples by
//! `timestamp` and `source`, all strings.

use std::collections::{BTreeMap, HashMap};
use std::ops::RangeBounds as _;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use ouraring::DateTimeRange;

use crate::json::Json;

/// A line of a stored file that cannot be used. `line` counts from 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineError {
    pub line: usize,
    pub reason: String,
}

/// A collection or listing document: one line of `<name>.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    /// The value of the day field when it is a string, else `None`.
    day: Option<String>,
    id: String,
    line: String,
}

impl Document {
    /// A document from a response. Fails without a string `id`: it could
    /// neither replace its earlier version nor be replaced later.
    pub fn from_fetched(value: &Json, day_field: Option<&str>) -> Result<Self, String> {
        Self::from_value(value, compact(value)?, day_field)
    }

    fn from_stored(line: &str, day_field: Option<&str>) -> Result<Self, String> {
        Self::from_value(&parse_stored(line)?, line.to_owned(), day_field)
    }

    fn from_value(value: &Json, line: String, day_field: Option<&str>) -> Result<Self, String> {
        if !value.is_object() {
            return Err("not a JSON object".to_owned());
        }
        let id = value
            .get("id")
            .and_then(Json::as_str)
            .ok_or_else(|| "a document without a string `id`".to_owned())?
            .to_owned();
        let day = day_field
            .and_then(|field| value.get(field))
            .and_then(Json::as_str)
            .map(str::to_owned);
        Ok(Self { day, id, line })
    }

    /// The day field as a date, when it is one.
    pub fn day(&self) -> Option<Date> {
        self.day.as_deref().and_then(|day| day.parse().ok())
    }

    /// The file order: by day, documents without one first, then by `id`.
    fn sort_key(&self) -> (Option<&str>, &str) {
        (self.day.as_deref(), &self.id)
    }
}

/// Parses a stored collection file. Refuses a line it cannot use, and a
/// repeated `id`, rather than dropping anything.
pub fn parse_documents(text: &str, day_field: Option<&str>) -> Result<Vec<Document>, LineError> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut documents = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let document = Document::from_stored(line, day_field).map_err(|reason| LineError {
            line: number,
            reason,
        })?;
        if let Some(first) = seen.insert(document.id.clone(), number) {
            return Err(LineError {
                line: number,
                reason: format!("repeats the `id` of line {first}"),
            });
        }
        documents.push(document);
    }
    Ok(documents)
}

/// The newest dated document, the stored state of a collection.
pub fn newest_day(documents: &[Document]) -> Option<Date> {
    documents.iter().filter_map(Document::day).max()
}

/// What a collection merge did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DocumentCounts {
    /// Distinct IDs in the response.
    pub fetched: usize,
    /// IDs that were not stored.
    pub new: usize,
    /// Stored IDs whose document changed.
    pub updated: usize,
    /// Documents in the file afterwards.
    pub total: usize,
}

impl DocumentCounts {
    pub fn changed(&self) -> bool {
        self.new > 0 || self.updated > 0
    }
}

/// Merges by `id`: a fetched document replaces the stored one with the same
/// `id` (the last one wins if the response repeats an `id`); stored
/// documents that were not fetched stay. Sorted by [`Document::sort_key`].
pub fn merge_documents(
    stored: Vec<Document>,
    fetched: Vec<Document>,
) -> (Vec<Document>, DocumentCounts) {
    let mut fetched_by_id: HashMap<String, Document> = HashMap::new();
    for document in fetched {
        fetched_by_id.insert(document.id.clone(), document);
    }
    let mut counts = DocumentCounts {
        fetched: fetched_by_id.len(),
        ..DocumentCounts::default()
    };
    let mut merged: HashMap<String, Document> = stored
        .into_iter()
        .map(|document| (document.id.clone(), document))
        .collect();
    for (id, document) in fetched_by_id {
        match merged.insert(id, document.clone()) {
            None => counts.new += 1,
            Some(old) if old.line != document.line => counts.updated += 1,
            Some(_) => {}
        }
    }
    let mut merged: Vec<Document> = merged.into_values().collect();
    merged.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));
    counts.total = merged.len();
    (merged, counts)
}

/// The bytes of a file: one line per document.
pub fn render_documents(documents: &[Document]) -> Vec<u8> {
    render(documents.iter().map(|d| d.line.as_str()))
}

/// Samples are unique by instant, plus `source` for heart rate.
type SampleKey = (Timestamp, Option<String>);

/// A time-series sample: one line of `<name>/<UTC day>.jsonl`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    at: Timestamp,
    source: Option<String>,
    line: String,
}

impl Sample {
    /// A sample from a response. Fails without a `timestamp` that is an
    /// instant: the sample could not be placed in a day file.
    pub fn from_fetched(value: &Json, keyed_by_source: bool) -> Result<Self, String> {
        Self::from_value(value, compact(value)?, keyed_by_source)
    }

    fn from_stored(line: &str, keyed_by_source: bool) -> Result<Self, String> {
        Self::from_value(&parse_stored(line)?, line.to_owned(), keyed_by_source)
    }

    fn from_value(value: &Json, line: String, keyed_by_source: bool) -> Result<Self, String> {
        if !value.is_object() {
            return Err("not a JSON object".to_owned());
        }
        let at = value
            .get("timestamp")
            .and_then(Json::as_str)
            .and_then(|timestamp| timestamp.parse::<Timestamp>().ok())
            .ok_or_else(|| "a sample without a `timestamp` with a UTC offset".to_owned())?;
        let source = if keyed_by_source {
            value
                .get("source")
                .and_then(Json::as_str)
                .map(str::to_owned)
        } else {
            None
        };
        Ok(Self { at, source, line })
    }

    /// The instant of the sample.
    pub fn at(&self) -> Timestamp {
        self.at
    }

    /// The UTC date of the sample: the day file it belongs in.
    pub fn day(&self) -> Date {
        self.at.to_zoned_datetime(TimeZone::UTC).date()
    }

    fn key(&self) -> SampleKey {
        (self.at, self.source.clone())
    }
}

/// Parses a stored day file, refusing unusable lines and repeated keys.
pub fn parse_samples(text: &str, keyed_by_source: bool) -> Result<Vec<Sample>, LineError> {
    let mut seen: HashMap<SampleKey, usize> = HashMap::new();
    let mut samples = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let sample = Sample::from_stored(line, keyed_by_source).map_err(|reason| LineError {
            line: number,
            reason,
        })?;
        if let Some(first) = seen.insert(sample.key(), number) {
            return Err(LineError {
                line: number,
                reason: format!("repeats the timestamp (and source) of line {first}"),
            });
        }
        samples.push(sample);
    }
    Ok(samples)
}

/// Fetched samples by UTC day, deduplicated (the last one wins).
#[derive(Debug, Default)]
pub struct Buckets(BTreeMap<Date, BTreeMap<SampleKey, Sample>>);

impl Buckets {
    pub fn add(&mut self, sample: Sample) {
        self.0
            .entry(sample.day())
            .or_default()
            .insert(sample.key(), sample);
    }

    /// Distinct samples across all days.
    pub fn len(&self) -> usize {
        self.0.values().map(BTreeMap::len).sum()
    }

    pub fn into_days(self) -> impl Iterator<Item = (Date, Vec<Sample>)> {
        self.0
            .into_iter()
            .map(|(day, samples)| (day, samples.into_values().collect()))
    }
}

/// What merging one day file did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DayCounts {
    pub new: usize,
    pub updated: usize,
    /// Stored samples inside the window that the response no longer has.
    pub removed: usize,
    pub total: usize,
}

impl DayCounts {
    pub fn changed(&self) -> bool {
        self.new > 0 || self.updated > 0 || self.removed > 0
    }
}

/// Merges one day's fetched samples into its stored samples.
///
/// Inside `window` the response is authoritative: stored samples there are
/// replaced by the fetched ones, so a sample Oura revised or withdrew does
/// not linger. Stored samples outside the window (the rest of a day the
/// window only partly covers) are kept. A fetched sample with the same key
/// as a stored one replaces it wherever it lies.
///
/// Only called for days with at least one fetched sample: a day the response
/// says nothing about is left untouched, so an empty or truncated answer
/// never deletes stored data.
pub fn merge_day(
    stored: Vec<Sample>,
    fetched: Vec<Sample>,
    window: &DateTimeRange,
) -> (Vec<Sample>, DayCounts) {
    let in_window = |at: Timestamp| window.contains(&at);
    let mut merged: BTreeMap<SampleKey, Sample> = BTreeMap::new();
    let mut replaced: HashMap<SampleKey, Sample> = HashMap::new();
    for sample in stored {
        if in_window(sample.at) {
            replaced.insert(sample.key(), sample);
        } else {
            merged.insert(sample.key(), sample);
        }
    }
    let mut counts = DayCounts::default();
    for sample in fetched {
        let key = sample.key();
        let old = replaced.remove(&key).or_else(|| merged.remove(&key));
        match old {
            None => counts.new += 1,
            Some(old) if old.line != sample.line => counts.updated += 1,
            Some(_) => {}
        }
        merged.insert(key, sample);
    }
    counts.removed = replaced.len();
    counts.total = merged.len();
    (merged.into_values().collect(), counts)
}

/// The bytes of a day file: one line per sample, in time order.
pub fn render_samples(samples: &[Sample]) -> Vec<u8> {
    render(samples.iter().map(|s| s.line.as_str()))
}

fn render<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<u8> {
    let mut bytes = Vec::new();
    for line in lines {
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
    }
    bytes
}

fn compact(value: &Json) -> Result<String, String> {
    value
        .to_line()
        .map_err(|e| format!("cannot be written as JSON ({e})"))
}

/// Parses a stored line. The reason names a column, never the line: it is
/// health data.
fn parse_stored(line: &str) -> Result<Json, String> {
    Json::parse(line).map_err(|e| format!("not valid JSON (column {})", e.column()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;
    use serde_json::{Value, json};

    fn json_of(value: Value) -> Json {
        Json::parse(&value.to_string()).unwrap()
    }

    fn doc(value: Value) -> Document {
        Document::from_fetched(&json_of(value), Some("day")).unwrap()
    }

    fn lines(bytes: &[u8]) -> Vec<&str> {
        std::str::from_utf8(bytes).unwrap().lines().collect()
    }

    #[test]
    fn fetched_numbers_keep_their_spelling() {
        let document = Document::from_fetched(
            &Json::parse("{\"y\": 1e3, \"id\": \"a\", \"x\": 1.10}").unwrap(),
            Some("day"),
        )
        .unwrap();
        assert_eq!(document.line, "{\"id\":\"a\",\"x\":1.10,\"y\":1e3}");
        let sample = Sample::from_fetched(
            &Json::parse("{\"timestamp\": \"2026-11-01T00:00:00Z\", \"v\": -0.0}").unwrap(),
            false,
        )
        .unwrap();
        assert_eq!(
            sample.line,
            "{\"timestamp\":\"2026-11-01T00:00:00Z\",\"v\":-0.0}"
        );
    }

    /// ouraring 0.3 wrote `1.10` as `1.1`. Such a line is replaced when
    /// Oura sends it again spelled differently, kept when the spellings
    /// agree, and kept byte for byte when it is not fetched.
    #[test]
    fn a_line_written_by_0_3_is_replaced_only_where_oura_spells_it_differently() {
        let stored = parse_documents(
            "{\"day\":\"2026-11-01\",\"id\":\"a\",\"x\":1.1}\n\
             {\"day\":\"2026-11-02\",\"id\":\"b\",\"x\":2.5}\n\
             {\"day\":\"2026-11-03\",\"id\":\"c\",\"x\":1000.0}\n",
            Some("day"),
        )
        .unwrap();
        let fetched =
            |text: &str| Document::from_fetched(&Json::parse(text).unwrap(), Some("day")).unwrap();
        let (merged, counts) = merge_documents(
            stored,
            vec![
                fetched("{\"id\":\"a\",\"day\":\"2026-11-01\",\"x\":1.10}"),
                fetched("{\"id\":\"b\",\"day\":\"2026-11-02\",\"x\":2.5}"),
            ],
        );
        assert_eq!(
            counts,
            DocumentCounts {
                fetched: 2,
                new: 0,
                updated: 1,
                total: 3
            }
        );
        assert_eq!(
            lines(&render_documents(&merged)),
            [
                "{\"day\":\"2026-11-01\",\"id\":\"a\",\"x\":1.10}",
                "{\"day\":\"2026-11-02\",\"id\":\"b\",\"x\":2.5}",
                "{\"day\":\"2026-11-03\",\"id\":\"c\",\"x\":1000.0}",
            ]
        );
    }

    #[test]
    fn a_refetched_document_replaces_the_stored_one_and_others_stay() {
        let stored = parse_documents(
            "{\"day\":\"2026-11-01\",\"id\":\"a\",\"score\":70}\n\
             {\"day\":\"2026-11-02\",\"id\":\"b\",\"score\":71}\n\
             {\"day\":\"2026-11-03\",\"id\":\"c\",\"score\":72}\n",
            Some("day"),
        )
        .unwrap();
        let fetched = vec![
            doc(json!({"id": "b", "day": "2026-11-02", "score": 99})),
            doc(json!({"id": "c", "day": "2026-11-03", "score": 72})),
            doc(json!({"id": "d", "day": "2026-11-04", "score": 73})),
        ];
        let (merged, counts) = merge_documents(stored, fetched);
        assert_eq!(
            counts,
            DocumentCounts {
                fetched: 3,
                new: 1,
                updated: 1,
                total: 4
            }
        );
        assert!(counts.changed());
        assert_eq!(
            lines(&render_documents(&merged)),
            [
                "{\"day\":\"2026-11-01\",\"id\":\"a\",\"score\":70}",
                "{\"day\":\"2026-11-02\",\"id\":\"b\",\"score\":99}",
                "{\"day\":\"2026-11-03\",\"id\":\"c\",\"score\":72}",
                "{\"day\":\"2026-11-04\",\"id\":\"d\",\"score\":73}",
            ]
        );
    }

    #[test]
    fn unchanged_documents_change_nothing() {
        let text = "{\"day\":\"2026-11-01\",\"id\":\"a\",\"x\":{\"a\":[1.5,null],\"b\":1}}\n";
        let stored = parse_documents(text, Some("day")).unwrap();
        // Key order in the response does not matter: lines are compact JSON
        // with sorted keys, which is what a stored line already is.
        let fetched: Value = serde_json::from_str(
            "{\"x\":{\"a\":[1.5,null],\"b\":1},\"id\":\"a\",\"day\":\"2026-11-01\"}",
        )
        .unwrap();
        let (merged, counts) = merge_documents(stored, vec![doc(fetched)]);
        assert!(!counts.changed(), "{counts:?}");
        assert_eq!(
            counts,
            DocumentCounts {
                fetched: 1,
                new: 0,
                updated: 0,
                total: 1
            }
        );
        assert_eq!(render_documents(&merged), text.as_bytes());
    }

    #[test]
    fn a_repeated_id_in_the_response_is_stored_once_and_the_last_wins() {
        let fetched = vec![
            doc(json!({"id": "a", "day": "2026-11-01", "v": 1})),
            doc(json!({"id": "a", "day": "2026-11-01", "v": 2})),
        ];
        let (merged, counts) = merge_documents(Vec::new(), fetched);
        assert_eq!(counts.fetched, 1);
        assert_eq!(counts.new, 1);
        assert_eq!(
            lines(&render_documents(&merged)),
            ["{\"day\":\"2026-11-01\",\"id\":\"a\",\"v\":2}"]
        );
    }

    #[test]
    fn sorted_by_day_then_id_with_undated_documents_first() {
        let fetched = vec![
            doc(json!({"id": "z", "day": "2026-11-02"})),
            doc(json!({"id": "b", "day": "2026-11-01"})),
            doc(json!({"id": "y"})),
            doc(json!({"id": "a", "day": "2026-11-02"})),
            doc(json!({"id": "x", "day": 5})),
            doc(json!({"id": "c", "day": "2026-11-01"})),
        ];
        let (merged, _) = merge_documents(Vec::new(), fetched);
        let ids: Vec<&str> = merged.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["x", "y", "b", "c", "a", "z"]);
    }

    #[test]
    fn the_day_field_is_per_endpoint() {
        let value = json!({"id": "t", "start_day": "2026-11-03", "day": "1999-01-01"});
        let tag = Document::from_fetched(&json_of(value.clone()), Some("start_day")).unwrap();
        assert_eq!(tag.day(), Some(date(2026, 11, 3)));
        let listing = Document::from_fetched(&json_of(value), None).unwrap();
        assert_eq!(listing.day(), None);
    }

    /// A golden file: the exact bytes of a merged collection.
    #[test]
    fn merged_bytes_are_stable() {
        let stored = parse_documents(
            "{\"day\":\"2026-11-02\",\"id\":\"b\",\"n\":1}\n",
            Some("day"),
        )
        .unwrap();
        let fetched = vec![
            doc(
                json!({"id": "c", "day": "2026-11-01", "nested": {"z": 1, "a": [true, null, 0.25]}, "text": "é\"\n"}),
            ),
            doc(json!({"id": "a", "day": "2026-11-02", "big": 12345678901234_i64})),
            doc(json!({"id": "u"})),
        ];
        let (merged, _) = merge_documents(stored, fetched);
        let expected = "{\"id\":\"u\"}\n\
            {\"day\":\"2026-11-01\",\"id\":\"c\",\"nested\":{\"a\":[true,null,0.25],\"z\":1},\"text\":\"é\\\"\\n\"}\n\
            {\"big\":12345678901234,\"day\":\"2026-11-02\",\"id\":\"a\"}\n\
            {\"day\":\"2026-11-02\",\"id\":\"b\",\"n\":1}\n";
        assert_eq!(
            String::from_utf8(render_documents(&merged)).unwrap(),
            expected
        );
    }

    #[test]
    fn stored_files_are_parsed_strictly() {
        for (text, line, reason) in [
            ("{\"id\":\"a\"}\nnot json\n", 2, "not valid JSON"),
            ("{\"id\":\"a\"}\n{\"id\":\"a\"\n", 2, "not valid JSON"),
            ("[1]\n", 1, "not a JSON object"),
            ("{\"id\":1}\n", 1, "without a string `id`"),
            ("{\"id\":\"a\"}\n\n{\"id\":\"b\"}\n", 2, "not valid JSON"),
            (
                "{\"id\":\"a\"}\n{\"id\":\"b\"}\n{\"id\":\"a\"}\n",
                3,
                "repeats the `id` of line 1",
            ),
        ] {
            let error = parse_documents(text, Some("day")).unwrap_err();
            assert_eq!(error.line, line, "{text:?}");
            assert!(error.reason.contains(reason), "{text:?}: {error:?}");
        }
        assert_eq!(parse_documents("", Some("day")).unwrap(), Vec::new());
        // The reason never quotes the line: it is health data.
        let error = parse_documents("{\"id\":\"a\",\"score\":7", None).unwrap_err();
        assert!(!error.reason.contains("score"), "{error:?}");
    }

    #[test]
    fn newest_day_ignores_undated_documents() {
        let documents = parse_documents(
            "{\"id\":\"a\",\"day\":\"2026-11-03\"}\n{\"id\":\"b\",\"day\":\"2026-12-01\"}\n\
             {\"id\":\"c\"}\n{\"id\":\"d\",\"day\":\"garbage\"}\n{\"id\":\"e\",\"day\":\"2026-11-30\"}\n",
            Some("day"),
        )
        .unwrap();
        assert_eq!(newest_day(&documents), Some(date(2026, 12, 1)));
        assert_eq!(newest_day(&[]), None);
    }

    #[test]
    fn documents_without_an_id_are_refused() {
        assert!(
            Document::from_fetched(&json_of(json!({"day": "2026-11-01"})), Some("day")).is_err()
        );
        assert!(Document::from_fetched(&json_of(json!("x")), Some("day")).is_err());
    }

    fn hr(timestamp: &str, source: &str, bpm: i64) -> Sample {
        Sample::from_fetched(
            &json_of(json!({"bpm": bpm, "source": source, "timestamp": timestamp})),
            true,
        )
        .unwrap()
    }

    fn battery(timestamp: &str, level: i64) -> Sample {
        Sample::from_fetched(
            &json_of(json!({"level": level, "timestamp": timestamp})),
            false,
        )
        .unwrap()
    }

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn window(start: &str, end: &str) -> DateTimeRange {
        DateTimeRange::new(ts(start), ts(end))
    }

    #[test]
    fn samples_are_bucketed_by_utc_date_and_deduplicated() {
        let mut buckets = Buckets::default();
        for sample in [
            hr("2026-11-01T23:59:59+00:00", "awake", 60),
            // 00:30 in Tokyo is still 2026-11-01 in UTC.
            hr("2026-11-02T00:30:00+09:00", "awake", 61),
            hr("2026-11-02T00:00:00Z", "rest", 50),
            hr("2026-11-02T00:00:00.000+00:00", "rest", 51),
            hr("2026-11-02T00:00:00Z", "workout", 120),
        ] {
            buckets.add(sample);
        }
        assert_eq!(buckets.len(), 4);
        let days: Vec<(Date, Vec<String>)> = buckets
            .into_days()
            .map(|(day, samples)| (day, samples.into_iter().map(|s| s.line).collect()))
            .collect();
        assert_eq!(
            days,
            vec![
                (
                    date(2026, 11, 1),
                    vec![
                        "{\"bpm\":61,\"source\":\"awake\",\"timestamp\":\"2026-11-02T00:30:00+09:00\"}"
                            .to_owned(),
                        "{\"bpm\":60,\"source\":\"awake\",\"timestamp\":\"2026-11-01T23:59:59+00:00\"}"
                            .to_owned(),
                    ]
                ),
                (
                    date(2026, 11, 2),
                    vec![
                        // The same instant written differently is one sample; the last wins.
                        "{\"bpm\":51,\"source\":\"rest\",\"timestamp\":\"2026-11-02T00:00:00.000+00:00\"}"
                            .to_owned(),
                        // Another source at the same instant is another sample.
                        "{\"bpm\":120,\"source\":\"workout\",\"timestamp\":\"2026-11-02T00:00:00Z\"}"
                            .to_owned(),
                    ]
                ),
            ]
        );
    }

    #[test]
    fn battery_samples_are_unique_by_instant_alone() {
        let mut buckets = Buckets::default();
        buckets.add(battery("2026-11-01T10:00:00Z", 50));
        buckets.add(battery("2026-11-01T10:00:00Z", 49));
        assert_eq!(buckets.len(), 1);
    }

    #[test]
    fn a_fully_covered_day_is_replaced_by_the_response() {
        let stored = vec![
            hr("2026-11-01T01:00:00Z", "awake", 60),
            hr("2026-11-01T02:00:00Z", "awake", 61),
            hr("2026-11-01T03:00:00Z", "awake", 62),
        ];
        let fetched = vec![
            hr("2026-11-01T01:00:00Z", "awake", 60),
            hr("2026-11-01T02:00:00Z", "awake", 65),
            hr("2026-11-01T04:00:00Z", "awake", 63),
        ];
        let (merged, counts) = merge_day(
            stored,
            fetched,
            &window("2026-11-01T00:00:00Z", "2026-11-02T00:00:00Z"),
        );
        assert_eq!(
            counts,
            DayCounts {
                new: 1,
                updated: 1,
                removed: 1,
                total: 3
            }
        );
        let bpm: Vec<&str> = merged.iter().map(|s| &s.line[7..9]).collect();
        assert_eq!(bpm, ["60", "65", "63"]);
    }

    #[test]
    fn a_partially_covered_day_keeps_the_samples_outside_the_window() {
        let stored = vec![
            hr("2026-11-01T01:00:00Z", "awake", 60),
            hr("2026-11-01T11:59:59Z", "awake", 61),
            hr("2026-11-01T12:00:00Z", "awake", 62),
            hr("2026-11-01T13:00:00Z", "awake", 63),
        ];
        // The window starts at noon: the morning was not asked for.
        let fetched = vec![hr("2026-11-01T14:00:00Z", "awake", 64)];
        let (merged, counts) = merge_day(
            stored,
            fetched,
            &window("2026-11-01T12:00:00Z", "2026-11-03T00:00:00Z"),
        );
        assert_eq!(
            counts,
            DayCounts {
                new: 1,
                updated: 0,
                removed: 2,
                total: 3
            }
        );
        let bpm: Vec<&str> = merged.iter().map(|s| &s.line[7..9]).collect();
        assert_eq!(bpm, ["60", "61", "64"]);
        // And a window that ends mid-day keeps the evening.
        let stored = vec![
            hr("2026-11-01T01:00:00Z", "awake", 60),
            hr("2026-11-01T20:00:00Z", "awake", 61),
        ];
        let (merged, counts) = merge_day(
            stored,
            vec![hr("2026-11-01T01:00:00Z", "awake", 70)],
            &window("2026-10-30T00:00:00Z", "2026-11-01T12:00:00Z"),
        );
        assert_eq!(counts.updated, 1);
        assert_eq!(counts.removed, 0);
        let bpm: Vec<&str> = merged.iter().map(|s| &s.line[7..9]).collect();
        assert_eq!(bpm, ["70", "61"]);
    }

    #[test]
    fn a_fetched_sample_at_the_window_end_replaces_its_stored_twin() {
        // Oura may treat end_datetime as inclusive and send a sample at the end.
        let stored = vec![hr("2026-11-02T00:00:00Z", "awake", 60)];
        let (merged, counts) = merge_day(
            stored,
            vec![hr("2026-11-02T00:00:00Z", "awake", 61)],
            &window("2026-11-01T00:00:00Z", "2026-11-02T00:00:00Z"),
        );
        assert_eq!(
            counts,
            DayCounts {
                new: 0,
                updated: 1,
                removed: 0,
                total: 1
            }
        );
        assert_eq!(merged.len(), 1);
    }

    #[test]
    fn identical_samples_change_nothing_and_render_the_same_bytes() {
        let text = "{\"bpm\":60,\"source\":\"awake\",\"timestamp\":\"2026-11-01T01:00:00+00:00\"}\n\
                    {\"bpm\":61,\"source\":\"rest\",\"timestamp\":\"2026-11-01T01:00:00+00:00\"}\n";
        let stored = parse_samples(text, true).unwrap();
        let fetched = parse_samples(text, true).unwrap();
        let (merged, counts) = merge_day(
            stored,
            fetched,
            &window("2026-11-01T00:00:00Z", "2026-11-02T00:00:00Z"),
        );
        assert!(!counts.changed(), "{counts:?}");
        assert_eq!(render_samples(&merged), text.as_bytes());
    }

    #[test]
    fn stored_day_files_are_parsed_strictly() {
        for (text, keyed, line, reason) in [
            (
                "{\"timestamp\":\"2026-11-01T00:00:00Z\"}\n{",
                false,
                2,
                "not valid JSON",
            ),
            (
                "{\"timestamp\":\"2026-11-01T00:00:00\"}\n",
                false,
                1,
                "without a `timestamp`",
            ),
            ("{\"bpm\":1}\n", true, 1, "without a `timestamp`"),
            ("3\n", true, 1, "not a JSON object"),
            (
                "{\"timestamp\":\"2026-11-01T00:00:00Z\",\"source\":\"a\"}\n\
                 {\"timestamp\":\"2026-11-01T00:00:00+00:00\",\"source\":\"a\"}\n",
                true,
                2,
                "repeats the timestamp",
            ),
        ] {
            let error = parse_samples(text, keyed).unwrap_err();
            assert_eq!(error.line, line, "{text:?}");
            assert!(error.reason.contains(reason), "{text:?}: {error:?}");
        }
        // Two sources at one instant are two samples.
        let two = "{\"timestamp\":\"2026-11-01T00:00:00Z\",\"source\":\"a\"}\n\
                   {\"timestamp\":\"2026-11-01T00:00:00Z\",\"source\":\"b\"}\n";
        assert_eq!(parse_samples(two, true).unwrap().len(), 2);
        assert!(parse_samples(two, false).is_err());
    }
}

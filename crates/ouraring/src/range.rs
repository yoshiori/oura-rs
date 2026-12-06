use std::ops::{
    Bound, Range, RangeBounds, RangeFrom, RangeFull, RangeInclusive, RangeTo, RangeToInclusive,
};

use jiff::{SignedDuration, Timestamp, civil::Date};

use crate::{Error, Result};

/// The longest time range Oura accepts in one datetime-series request.
///
/// A longer range is rejected with HTTP 400 ("Timerange between start and
/// endtime has to be less than or equal to 30 days").
pub(crate) const MAX_SERIES_WINDOW: SignedDuration = SignedDuration::from_hours(30 * 24);

/// The days a [date collection](crate::Collection) is listed for, with Rust's
/// range semantics: `a..=b` includes day `b`, `a..b` does not, and either
/// end may be open.
///
/// [`Collection::list`](crate::Collection::list) returns exactly the
/// documents whose day ([`Document::day`](crate::Document::day)) is in the
/// range. Oura's own bounds cannot be used for that as they are: in
/// production most collections include both `start_date` and `end_date`,
/// but `daily_activity` and `sleep` answer as if shifted by one day (for an
/// account in UTC+9, `[20, 22]` returned days 21 and 22), and the sandbox
/// excludes the `end_date` day everywhere (observed 2026-12-06). So the
/// request asks for one more day on each bounded side and the documents are
/// filtered by their day. A bound that is open stays open: with `..`
/// neither `start_date` nor `end_date` is sent, and Oura chooses the range.
///
/// Build one from a Rust range of [`jiff::civil::Date`]s:
///
/// ```
/// use jiff::civil::date;
/// use ouraring::DateRange;
///
/// let week: DateRange = (date(2026, 11, 1)..=date(2026, 11, 7)).into();
/// let same_week: DateRange = (date(2026, 11, 1)..date(2026, 11, 8)).into();
/// let since: DateRange = (date(2026, 11, 1)..).into();
/// let until: DateRange = (..=date(2026, 11, 7)).into();
/// let before: DateRange = (..date(2026, 11, 8)).into();
/// let oura_default: DateRange = (..).into();
/// assert!(std::ops::RangeBounds::contains(&week, &date(2026, 11, 7)));
/// # let _ = (same_week, since, until, before, oura_default);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DateRange {
    start: Bound<Date>,
    end: Bound<Date>,
}

impl DateRange {
    /// Creates a range from its bounds, as [`RangeBounds`] describes them.
    pub fn new(start: Bound<Date>, end: Bound<Date>) -> Self {
        Self { start, end }
    }

    /// The `start_date` / `end_date` query for this range, one day wider on
    /// each bounded side; `None` if the range holds no day, so nothing needs
    /// to be requested.
    pub(crate) fn widened_query(&self) -> Result<Option<Vec<(String, String)>>> {
        let first = match self.start {
            Bound::Included(day) => Some(day),
            Bound::Excluded(day) => match day.tomorrow() {
                Ok(next) => Some(next),
                Err(_) => return Ok(None),
            },
            Bound::Unbounded => None,
        };
        let last = match self.end {
            Bound::Included(day) => Some(day),
            Bound::Excluded(day) => match day.yesterday() {
                Ok(previous) => Some(previous),
                Err(_) => return Ok(None),
            },
            Bound::Unbounded => None,
        };
        if let (Some(first), Some(last)) = (first, last)
            && first > last
        {
            return Ok(None);
        }
        let mut query = Vec::new();
        if let Some(first) = first {
            let start = first.yesterday().map_err(|_| out_of_range(first))?;
            query.push(("start_date".to_owned(), start.to_string()));
        }
        if let Some(last) = last {
            let end = last.tomorrow().map_err(|_| out_of_range(last))?;
            query.push(("end_date".to_owned(), end.to_string()));
        }
        Ok(Some(query))
    }
}

fn out_of_range(day: Date) -> Error {
    Error::invalid_argument(format!(
        "the date range reaches {day}, the edge of the dates this crate can represent, so the \
         day beyond it cannot be requested; pass a range of real dates"
    ))
}

impl Default for DateRange {
    /// No bounds (`..`): Oura chooses the range.
    fn default() -> Self {
        Self::new(Bound::Unbounded, Bound::Unbounded)
    }
}

impl RangeBounds<Date> for DateRange {
    fn start_bound(&self) -> Bound<&Date> {
        self.start.as_ref()
    }

    fn end_bound(&self) -> Bound<&Date> {
        self.end.as_ref()
    }
}

impl From<Range<Date>> for DateRange {
    fn from(range: Range<Date>) -> Self {
        Self::new(Bound::Included(range.start), Bound::Excluded(range.end))
    }
}

impl From<RangeInclusive<Date>> for DateRange {
    fn from(range: RangeInclusive<Date>) -> Self {
        let (start, end) = range.into_inner();
        Self::new(Bound::Included(start), Bound::Included(end))
    }
}

impl From<RangeFrom<Date>> for DateRange {
    fn from(range: RangeFrom<Date>) -> Self {
        Self::new(Bound::Included(range.start), Bound::Unbounded)
    }
}

impl From<RangeTo<Date>> for DateRange {
    fn from(range: RangeTo<Date>) -> Self {
        Self::new(Bound::Unbounded, Bound::Excluded(range.end))
    }
}

impl From<RangeToInclusive<Date>> for DateRange {
    fn from(range: RangeToInclusive<Date>) -> Self {
        Self::new(Bound::Unbounded, Bound::Included(range.end))
    }
}

impl From<RangeFull> for DateRange {
    fn from(_: RangeFull) -> Self {
        Self::default()
    }
}

impl From<(Bound<Date>, Bound<Date>)> for DateRange {
    fn from((start, end): (Bound<Date>, Bound<Date>)) -> Self {
        Self::new(start, end)
    }
}

/// A `[start, end)` time range for a datetime series such as heart rate.
///
/// Build one from a Rust range of [`jiff::Timestamp`]s (`start..end`).
/// [`Series::list`](crate::Series::list) splits it into windows of at most
/// 30 days, the most Oura accepts per request. An empty or inverted range
/// (`start >= end`) sends no request and yields nothing.
///
/// Bounds are sent as RFC 3339 UTC (`2026-11-01T00:00:00Z`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DateTimeRange {
    start: Timestamp,
    end: Timestamp,
}

impl DateTimeRange {
    /// Creates a range from `start` to `end`.
    pub fn new(start: Timestamp, end: Timestamp) -> Self {
        Self { start, end }
    }

    /// The start bound.
    pub fn start(&self) -> Timestamp {
        self.start
    }

    /// The end bound.
    pub fn end(&self) -> Timestamp {
        self.end
    }

    /// The consecutive windows of at most 30 days that
    /// [`Series::list`](crate::Series::list) requests for this range, in
    /// order.
    ///
    /// Adjacent windows share their boundary instant (`[a, b]`, `[b, c]`). An
    /// empty or inverted range has no windows. Useful to list a series
    /// through [`Raw::list`](crate::Raw::list), which sends one range per call.
    pub fn windows(self) -> impl Iterator<Item = DateTimeRange> {
        split_windows(self.start, self.end, MAX_SERIES_WINDOW)
            .into_iter()
            .map(|(start, end)| DateTimeRange::new(start, end))
    }

    pub(crate) fn window_queries(self) -> Vec<Vec<(String, String)>> {
        self.windows()
            .map(|window| {
                vec![
                    ("start_datetime".to_owned(), window.start.to_string()),
                    ("end_datetime".to_owned(), window.end.to_string()),
                ]
            })
            .collect()
    }
}

impl From<Range<Timestamp>> for DateTimeRange {
    fn from(range: Range<Timestamp>) -> Self {
        Self::new(range.start, range.end)
    }
}

/// Splits `[start, end)` into consecutive windows no longer than `max`.
///
/// Adjacent windows share their boundary instant (`[a, b], [b, c]`) because it
/// is not yet known whether Oura treats `end_datetime` as inclusive. Nothing
/// is deduplicated. An empty or inverted range yields no windows.
fn split_windows(
    start: Timestamp,
    end: Timestamp,
    max: SignedDuration,
) -> Vec<(Timestamp, Timestamp)> {
    let mut windows = Vec::new();
    let mut window_start = start;
    while window_start < end {
        let window_end = match window_start.checked_add(max) {
            Ok(t) if t < end => t,
            _ => end,
        };
        windows.push((window_start, window_end));
        window_start = window_end;
    }
    windows
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn day(n: i64) -> SignedDuration {
        SignedDuration::from_hours(24 * n)
    }

    #[test]
    fn exactly_thirty_days_is_one_window() {
        let start = ts("2026-11-01T00:00:00Z");
        let end = start.checked_add(day(30)).unwrap();
        assert_eq!(
            split_windows(start, end, MAX_SERIES_WINDOW),
            vec![(start, end)]
        );
    }

    #[test]
    fn thirty_days_and_a_second_is_two_windows_sharing_the_boundary() {
        let start = ts("2026-11-01T00:00:00Z");
        let boundary = start.checked_add(day(30)).unwrap();
        let end = boundary.checked_add(SignedDuration::from_secs(1)).unwrap();
        assert_eq!(
            split_windows(start, end, MAX_SERIES_WINDOW),
            vec![(start, boundary), (boundary, end)]
        );
    }

    #[test]
    fn long_range_is_covered_without_gaps_or_overlap() {
        let start = ts("2026-01-01T00:00:00Z");
        let end = start.checked_add(day(95)).unwrap();
        let windows = split_windows(start, end, MAX_SERIES_WINDOW);
        assert_eq!(windows.len(), 4);
        assert_eq!(windows.first().unwrap().0, start);
        assert_eq!(windows.last().unwrap().1, end);
        for pair in windows.windows(2) {
            assert_eq!(pair[0].1, pair[1].0);
        }
        for (a, b) in &windows {
            assert!(a.duration_until(*b) <= MAX_SERIES_WINDOW);
        }
    }

    #[test]
    fn short_range_is_one_window() {
        let start = ts("2026-11-01T00:00:00Z");
        let end = ts("2026-11-01T01:00:00Z");
        assert_eq!(
            split_windows(start, end, MAX_SERIES_WINDOW),
            vec![(start, end)]
        );
    }

    #[test]
    fn empty_and_inverted_ranges_have_no_windows() {
        let a = ts("2026-11-01T00:00:00Z");
        let b = ts("2026-11-02T00:00:00Z");
        assert!(split_windows(a, a, MAX_SERIES_WINDOW).is_empty());
        assert!(split_windows(b, a, MAX_SERIES_WINDOW).is_empty());
    }

    #[test]
    fn window_queries_use_rfc3339_utc() {
        let range =
            DateTimeRange::from(ts("2026-11-01T09:00:00+09:00")..ts("2026-11-02T00:00:00Z"));
        assert_eq!(
            range.window_queries(),
            vec![vec![
                (
                    "start_datetime".to_owned(),
                    "2026-11-01T00:00:00Z".to_owned()
                ),
                ("end_datetime".to_owned(), "2026-11-02T00:00:00Z".to_owned()),
            ]]
        );
    }

    #[test]
    fn windows_are_the_ranges_series_list_requests() {
        let start = ts("2026-01-01T00:00:00Z");
        let middle = start.checked_add(day(30)).unwrap();
        let end = start.checked_add(day(45)).unwrap();
        let range = DateTimeRange::new(start, end);
        assert_eq!(
            range.windows().collect::<Vec<_>>(),
            vec![
                DateTimeRange::new(start, middle),
                DateTimeRange::new(middle, end)
            ]
        );
        assert_eq!(DateTimeRange::new(end, start).windows().count(), 0);
    }

    fn dates(query: Option<Vec<(String, String)>>) -> Option<Vec<String>> {
        query.map(|q| q.into_iter().map(|(k, v)| format!("{k}={v}")).collect())
    }

    fn widened(range: impl Into<DateRange>) -> Option<Vec<String>> {
        dates(range.into().widened_query().unwrap())
    }

    #[test]
    fn date_ranges_have_rust_range_semantics() {
        let a = date(2026, 11, 1);
        let b = date(2026, 11, 7);
        let contains = |r: DateRange, d: Date| r.contains(&d);
        let cases: [(DateRange, [bool; 4]); 7] = [
            // Contains the day before a, a, b, the day after b?
            ((a..=b).into(), [false, true, true, false]),
            ((a..b).into(), [false, true, false, false]),
            ((a..).into(), [false, true, true, true]),
            ((..b).into(), [true, true, false, false]),
            ((..=b).into(), [true, true, true, false]),
            ((..).into(), [true, true, true, true]),
            (
                (Bound::Excluded(a), Bound::Included(b)).into(),
                [false, false, true, false],
            ),
        ];
        let days = [a.yesterday().unwrap(), a, b, b.tomorrow().unwrap()];
        for (range, expected) in cases {
            let found = days.map(|d| contains(range, d));
            assert_eq!(found, expected, "{range:?}");
        }
        assert_eq!(DateRange::default(), DateRange::from(..));
    }

    #[test]
    fn the_request_is_one_day_wider_on_each_bounded_side() {
        let a = date(2026, 11, 1);
        let b = date(2026, 11, 7);
        let both = Some(vec![
            "start_date=2026-10-31".to_owned(),
            "end_date=2026-11-08".to_owned(),
        ]);
        assert_eq!(widened(a..=b), both);
        assert_eq!(widened(a..date(2026, 11, 8)), both);
        assert_eq!(
            widened((Bound::Excluded(date(2026, 10, 31)), Bound::Included(b))),
            both
        );
        assert_eq!(widened(a..), Some(vec!["start_date=2026-10-31".to_owned()]));
        assert_eq!(widened(..=b), Some(vec!["end_date=2026-11-08".to_owned()]));
        assert_eq!(widened(..b), Some(vec!["end_date=2026-11-07".to_owned()]));
        assert_eq!(widened(..), Some(vec![]));
        assert_eq!(
            widened(a..=a),
            Some(vec![
                "start_date=2026-10-31".to_owned(),
                "end_date=2026-11-02".to_owned()
            ])
        );
    }

    #[test]
    fn empty_date_ranges_request_nothing() {
        let a = date(2026, 11, 1);
        let b = date(2026, 11, 7);
        assert_eq!(widened(a..a), None);
        assert_eq!(widened(b..=a), None);
        assert_eq!(widened(b..a), None);
        assert_eq!(widened(..Date::MIN), None);
        assert_eq!(
            widened((Bound::Excluded(Date::MAX), Bound::Unbounded)),
            None
        );
        assert_eq!(
            widened((Bound::Excluded(a), Bound::Excluded(a.tomorrow().unwrap()))),
            None
        );
    }

    #[test]
    fn widening_past_the_representable_dates_is_an_invalid_argument() {
        for range in [
            DateRange::from(Date::MIN..=date(2026, 11, 1)),
            DateRange::from(date(2026, 11, 1)..=Date::MAX),
            DateRange::from(Date::MIN..),
            DateRange::from(..=Date::MAX),
        ] {
            let error = range.widened_query().unwrap_err();
            assert!(
                matches!(&error, Error::InvalidArgument { message } if message.contains("edge of the dates")),
                "{range:?}: {error:?}"
            );
        }
    }
}

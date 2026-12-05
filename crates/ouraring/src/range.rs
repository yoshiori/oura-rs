use std::ops::{Range, RangeFrom, RangeFull, RangeInclusive, RangeToInclusive};

use jiff::{SignedDuration, Timestamp, civil::Date};

/// The longest time range Oura accepts in one datetime-series request.
///
/// A longer range is rejected with HTTP 400 ("Timerange between start and
/// endtime has to be less than or equal to 30 days").
pub(crate) const MAX_SERIES_WINDOW: SignedDuration = SignedDuration::from_hours(30 * 24);

/// Optional `start_date` / `end_date` bounds for a date collection.
///
/// Both bounds are sent to the API verbatim as `YYYY-MM-DD`; this crate does
/// not adjust them, so `a..=b` sends `end_date=b`. Oura's sandbox excludes the
/// `end_date` day; whether the production API does is not yet verified, and
/// this conversion may change before 1.0. With no bounds
/// ([`DateRange::default()`] or `..`) neither parameter is sent and Oura
/// chooses the default range.
///
/// Build one from a Rust range of [`jiff::civil::Date`]s:
///
/// ```
/// use jiff::civil::date;
/// use ouraring::DateRange;
///
/// let week: DateRange = (date(2026, 11, 1)..=date(2026, 11, 7)).into();
/// let since: DateRange = (date(2026, 11, 1)..).into();
/// let until: DateRange = (..=date(2026, 11, 7)).into();
/// let oura_default: DateRange = (..).into();
/// # let _ = (week, since, until, oura_default);
/// ```
///
/// There is deliberately no `From<Range<Date>>` (`a..b`) yet: which Rust range
/// maps onto `end_date` without date arithmetic depends on whether production
/// Oura includes the `end_date` day, which is not yet known.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct DateRange {
    start: Option<Date>,
    end: Option<Date>,
}

impl DateRange {
    /// Creates a range from optional bounds.
    pub fn new(start: Option<Date>, end: Option<Date>) -> Self {
        Self { start, end }
    }

    /// The `start_date` bound, if any.
    pub fn start(&self) -> Option<Date> {
        self.start
    }

    /// The `end_date` bound, if any.
    pub fn end(&self) -> Option<Date> {
        self.end
    }

    pub(crate) fn to_query(self) -> Vec<(String, String)> {
        let mut query = Vec::new();
        if let Some(start) = self.start {
            query.push(("start_date".to_owned(), start.to_string()));
        }
        if let Some(end) = self.end {
            query.push(("end_date".to_owned(), end.to_string()));
        }
        query
    }
}

impl From<RangeInclusive<Date>> for DateRange {
    fn from(range: RangeInclusive<Date>) -> Self {
        let (start, end) = range.into_inner();
        Self::new(Some(start), Some(end))
    }
}

impl From<RangeFrom<Date>> for DateRange {
    fn from(range: RangeFrom<Date>) -> Self {
        Self::new(Some(range.start), None)
    }
}

impl From<RangeToInclusive<Date>> for DateRange {
    fn from(range: RangeToInclusive<Date>) -> Self {
        Self::new(None, Some(range.end))
    }
}

impl From<RangeFull> for DateRange {
    fn from(_: RangeFull) -> Self {
        Self::default()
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

    #[test]
    fn date_range_conversions_pass_bounds_verbatim() {
        let a = date(2026, 11, 1);
        let b = date(2026, 11, 7);
        assert_eq!(DateRange::from(a..=b), DateRange::new(Some(a), Some(b)));
        assert_eq!(DateRange::from(a..), DateRange::new(Some(a), None));
        assert_eq!(DateRange::from(..=b), DateRange::new(None, Some(b)));
        assert_eq!(DateRange::from(..), DateRange::default());
        assert_eq!(
            DateRange::from(a..=b).to_query(),
            vec![
                ("start_date".to_owned(), "2026-11-01".to_owned()),
                ("end_date".to_owned(), "2026-11-07".to_owned()),
            ]
        );
        assert!(DateRange::default().to_query().is_empty());
    }
}

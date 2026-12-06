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
/// production most collections include both `start_date` and `end_date`;
/// others, `daily_activity` and `sleep` among them, leave out the
/// `start_date` or the `end_date` day (for an account in UTC+9); and the
/// sandbox excludes the `end_date` day everywhere (observed 2026-12-06). So
/// the request asks for one more day on each bounded side and the documents are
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

/// A time range for a datetime series such as heart rate: `start..end`
/// (end excluded) or `start..=end` (end included), as Rust ranges of
/// [`jiff::Timestamp`]s mean.
///
/// [`Series::list`](crate::Series::list) splits it into windows of at most
/// 30 days, the most Oura accepts per request, and yields the samples whose
/// instant is in the range, each once. An empty or inverted range sends no
/// request and yields nothing.
///
/// Oura's production API includes both `start_datetime` and `end_datetime`
/// (observed 2026-12-06), so a sample on the instant two windows share comes
/// back in both responses; each window keeps only its own part of the range
/// ([`contains`](RangeBounds::contains)), so the sample is yielded once. For
/// an end-inclusive range, the last request ends one second later, so the
/// end instant is covered whether or not Oura includes `end_datetime`.
///
/// Bounds are sent as RFC 3339 UTC (`2026-11-01T00:00:00Z`).
///
/// Build one with [`new`](Self::new) (`start..end`) or from a [`Range`] or
/// [`RangeInclusive`] of timestamps, and read it through [`RangeBounds`]
/// (`start_bound`, `end_bound`, `contains`). Both ends are required today,
/// so the start bound is always `Included` and the end bound `Included` or
/// `Excluded`; open ends (`start..`) may be accepted later, so code that
/// reads the bounds should not assume they are never `Unbounded`.
///
/// ```
/// use std::ops::RangeBounds as _;
/// use ouraring::DateTimeRange;
/// use ouraring::jiff::Timestamp;
///
/// let a: Timestamp = "2026-11-01T00:00:00Z".parse()?;
/// let b: Timestamp = "2026-11-02T00:00:00Z".parse()?;
/// assert!(!DateTimeRange::from(a..b).contains(&b));
/// assert!(DateTimeRange::from(a..=b).contains(&b));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DateTimeRange {
    start: Timestamp,
    end: Timestamp,
    end_included: bool,
}

impl DateTimeRange {
    /// Creates the range `start..end`, which leaves out `end`. For
    /// `start..=end`, convert a [`RangeInclusive`]: `DateTimeRange::from(start..=end)`.
    pub fn new(start: Timestamp, end: Timestamp) -> Self {
        Self {
            start,
            end,
            end_included: false,
        }
    }

    /// The range `start..=end`.
    fn inclusive(start: Timestamp, end: Timestamp) -> Self {
        Self {
            start,
            end,
            end_included: true,
        }
    }

    /// The consecutive windows of at most 30 days that
    /// [`Series::list`](crate::Series::list) requests for this range, in
    /// order.
    ///
    /// The windows partition the range: each but the last is `[a, b)`, and
    /// the last ends as the range does, so every instant of the range is in
    /// exactly one window. A request for a window still sends both of its
    /// bounds, and Oura includes `end_datetime`, so filter each response with
    /// its window's [`contains`](RangeBounds::contains) to avoid duplicates
    /// on the shared instants. An empty or inverted range has no windows.
    /// Useful to list a series through [`Raw::list`](crate::Raw::list), which
    /// sends one range per call:
    ///
    /// ```no_run
    /// use std::ops::{Bound, RangeBounds as _};
    /// use ouraring::jiff::{SignedDuration, Timestamp};
    /// use ouraring::{Client, DateTimeRange};
    ///
    /// # async fn run() -> Result<(), Box<dyn std::error::Error>> {
    /// let client = Client::sandbox();
    /// let start: Timestamp = "2026-10-01T00:00:00Z".parse()?;
    /// let end: Timestamp = "2026-12-01T00:00:00Z".parse()?;
    /// for window in DateTimeRange::new(start, end).windows() {
    ///     let mut query = Vec::new();
    ///     if let Bound::Included(start) = window.start_bound() {
    ///         query.push(("start_datetime", start.to_string()));
    ///     }
    ///     match window.end_bound() {
    ///         Bound::Excluded(end) => query.push(("end_datetime", end.to_string())),
    ///         // Ask a second later, in case Oura leaves out `end_datetime`.
    ///         Bound::Included(end) => {
    ///             let later = end.checked_add(SignedDuration::from_secs(1))?;
    ///             query.push(("end_datetime", later.to_string()));
    ///         }
    ///         Bound::Unbounded => {}
    ///     }
    ///     let query: Vec<(&str, &str)> = query.iter().map(|(k, v)| (*k, v.as_str())).collect();
    ///     let mut samples = client
    ///         .raw()
    ///         .list("/v2/sandbox/usercollection/heartrate", &query);
    ///     while let Some(sample) = samples.next().await? {
    ///         let at: Timestamp = sample["timestamp"].as_str().unwrap_or_default().parse()?;
    ///         if window.contains(&at) {
    ///             println!("{sample}");
    ///         }
    ///     }
    /// }
    /// # Ok(()) }
    /// ```
    pub fn windows(self) -> impl Iterator<Item = DateTimeRange> {
        // The last request of an end-inclusive range ends a second late (see
        // `query`), which must still fit in Oura's 30 days.
        let max = if self.end_included {
            MAX_SERIES_WINDOW - SignedDuration::from_secs(1)
        } else {
            MAX_SERIES_WINDOW
        };
        let mut windows: Vec<DateTimeRange> = split_windows(self.start, self.end, max)
            .into_iter()
            .map(|(start, end)| DateTimeRange::new(start, end))
            .collect();
        if self.end_included {
            match windows.last_mut() {
                Some(last) => last.end_included = true,
                None if self.start == self.end => windows.push(self),
                None => {}
            }
        }
        windows.into_iter()
    }

    /// The query of one window: its bounds, the end one second later when
    /// it is included.
    pub(crate) fn query(&self) -> Vec<(String, String)> {
        let end = if self.end_included {
            self.end
                .checked_add(SignedDuration::from_secs(1))
                .unwrap_or(self.end)
        } else {
            self.end
        };
        vec![
            ("start_datetime".to_owned(), self.start.to_string()),
            ("end_datetime".to_owned(), end.to_string()),
        ]
    }
}

impl RangeBounds<Timestamp> for DateTimeRange {
    fn start_bound(&self) -> Bound<&Timestamp> {
        Bound::Included(&self.start)
    }

    fn end_bound(&self) -> Bound<&Timestamp> {
        if self.end_included {
            Bound::Included(&self.end)
        } else {
            Bound::Excluded(&self.end)
        }
    }
}

impl From<Range<Timestamp>> for DateTimeRange {
    fn from(range: Range<Timestamp>) -> Self {
        Self::new(range.start, range.end)
    }
}

impl From<RangeInclusive<Timestamp>> for DateTimeRange {
    fn from(range: RangeInclusive<Timestamp>) -> Self {
        let (start, end) = range.into_inner();
        Self::inclusive(start, end)
    }
}

/// Splits `[start, end)` into consecutive windows no longer than `max`.
///
/// Adjacent windows meet at their boundary instant (`[a, b), [b, c)`). An
/// empty or inverted range yields no windows.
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

    fn queries(range: DateTimeRange) -> Vec<String> {
        range
            .windows()
            .flat_map(|w| w.query())
            .map(|(k, v)| format!("{k}={v}"))
            .collect()
    }

    #[test]
    fn window_queries_use_rfc3339_utc() {
        let range =
            DateTimeRange::from(ts("2026-11-01T09:00:00+09:00")..ts("2026-11-02T00:00:00Z"));
        assert_eq!(
            queries(range),
            [
                "start_datetime=2026-11-01T00:00:00Z",
                "end_datetime=2026-11-02T00:00:00Z"
            ]
        );
    }

    #[test]
    fn an_included_end_is_requested_a_second_later() {
        let range = DateTimeRange::from(ts("2026-11-01T00:00:00Z")..=ts("2026-11-02T00:00:00Z"));
        assert_eq!(
            queries(range),
            [
                "start_datetime=2026-11-01T00:00:00Z",
                "end_datetime=2026-11-02T00:00:01Z"
            ]
        );
    }

    #[test]
    fn date_time_ranges_have_rust_range_semantics() {
        let a = ts("2026-11-01T00:00:00Z");
        let b = ts("2026-11-02T00:00:00Z");
        let before = ts("2026-10-31T23:59:59Z");
        let half_open = DateTimeRange::from(a..b);
        let closed = DateTimeRange::from(a..=b);
        assert_eq!(half_open, DateTimeRange::new(a, b));
        assert_eq!(closed, DateTimeRange::inclusive(a, b));
        assert_eq!(half_open.end_bound(), Bound::Excluded(&b));
        assert_eq!(closed.end_bound(), Bound::Included(&b));
        for range in [half_open, closed] {
            assert_eq!(range.start_bound(), Bound::Included(&a));
            assert!(range.contains(&a));
            assert!(!range.contains(&before));
        }
        assert!(!half_open.contains(&b));
        assert!(closed.contains(&b));
    }

    #[test]
    fn windows_partition_the_range() {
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
        assert_eq!(DateTimeRange::new(start, start).windows().count(), 0);

        // Every instant is in exactly one window, the shared ones included.
        for range in [
            DateTimeRange::new(start, end),
            DateTimeRange::inclusive(start, end),
        ] {
            let windows: Vec<_> = range.windows().collect();
            for t in [start, middle, end, ts("2026-01-20T12:00:00Z")] {
                let holders = windows.iter().filter(|w| w.contains(&t)).count();
                assert_eq!(holders, usize::from(range.contains(&t)), "{t} in {range:?}");
            }
        }
    }

    #[test]
    fn an_inclusive_range_of_one_instant_is_one_window() {
        let t = ts("2026-11-01T00:00:00Z");
        let windows: Vec<_> = DateTimeRange::from(t..=t).windows().collect();
        assert_eq!(windows, [DateTimeRange::inclusive(t, t)]);
        assert!(windows[0].contains(&t));
    }

    #[test]
    fn inclusive_windows_fit_in_thirty_days_with_the_extra_second() {
        let start = ts("2026-01-01T00:00:00Z");
        let end = start.checked_add(day(60)).unwrap();
        for window in DateTimeRange::inclusive(start, end).windows() {
            let requested_end: Timestamp = window.query()[1].1.parse().unwrap();
            assert!(window.start.duration_until(requested_end) <= MAX_SERIES_WINDOW);
        }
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

use std::fmt;
use std::str::FromStr;

use jiff::Timestamp;
use jiff::tz::Offset;

/// An instant together with the UTC offset it was reported in.
///
/// Oura reports many timestamps as RFC 3339 strings with a numeric offset,
/// such as `2026-11-01T00:00:00.000+09:00`. `jiff::ZonedDateTime` cannot be
/// deserialized from such strings because they carry no `[time zone]`
/// annotation, and `jiff::Timestamp` would drop the offset. This type keeps
/// both.
///
/// # Equality and ordering
///
/// Equality, hashing and ordering consider **both** the instant and the
/// offset, so `2026-11-01T09:00:00+09:00` and `2026-11-01T00:00:00+00:00` are
/// *not* equal even though they are the same instant. This keeps `==`
/// consistent with the serialized form. Ordering sorts by instant first and
/// breaks ties by offset. To compare instants only, compare
/// [`timestamp()`](Self::timestamp).
///
/// # Format
///
/// Parsing accepts RFC 3339 date-times with a numeric offset or `Z`, with or
/// without fractional seconds. Formatting (`Display` and `Serialize`) writes
/// RFC 3339 with a numeric offset (`+00:00`, never `Z`) and fractional seconds
/// only when they are non-zero, so `2026-11-01T00:00:00.000+00:00` formats as
/// `2026-11-01T00:00:00+00:00`.
///
/// ```
/// use ouraring::OffsetDateTime;
///
/// let t: OffsetDateTime = "2026-11-01T07:30:00.000+09:00".parse()?;
/// assert_eq!(t.offset().seconds(), 9 * 3600);
/// assert_eq!(t.timestamp().to_string(), "2026-10-31T22:30:00Z");
/// assert_eq!(t.to_string(), "2026-11-01T07:30:00+09:00");
/// # Ok::<(), ouraring::ParseOffsetDateTimeError>(())
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OffsetDateTime {
    // Field order matters: the derived `Ord` compares the instant first.
    timestamp: Timestamp,
    offset: Offset,
}

impl OffsetDateTime {
    /// Creates a value from an instant and the offset to present it in.
    pub fn new(timestamp: Timestamp, offset: Offset) -> Self {
        Self { timestamp, offset }
    }

    /// The instant.
    pub fn timestamp(&self) -> Timestamp {
        self.timestamp
    }

    /// The UTC offset the instant was reported in.
    pub fn offset(&self) -> Offset {
        self.offset
    }

    /// Converts to a `jiff::ZonedDateTime` in a fixed-offset time zone.
    ///
    /// The result has no daylight-saving rules: arithmetic on it keeps the
    /// same offset.
    pub fn to_zoned_datetime(&self) -> jiff::ZonedDateTime {
        self.timestamp
            .to_zoned_datetime(jiff::tz::TimeZone::fixed(self.offset))
    }
}

impl fmt::Debug for OffsetDateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "OffsetDateTime({self})")
    }
}

impl fmt::Display for OffsetDateTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const PRINTER: jiff::fmt::temporal::DateTimePrinter =
            jiff::fmt::temporal::DateTimePrinter::new();
        f.write_str(&PRINTER.timestamp_with_offset_to_string(&self.timestamp, self.offset))
    }
}

impl FromStr for OffsetDateTime {
    type Err = ParseOffsetDateTimeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let invalid = |reason: String| ParseOffsetDateTimeError {
            input_len: s.len(),
            reason,
        };
        let pieces = jiff::fmt::temporal::Pieces::parse(s).map_err(|e| invalid(e.to_string()))?;
        if pieces.time_zone_annotation().is_some() {
            return Err(invalid("a [time zone] annotation is not allowed".into()));
        }
        let time = pieces
            .time()
            .ok_or_else(|| invalid("the time of day is missing".into()))?;
        let offset = pieces
            .to_numeric_offset()
            .ok_or_else(|| invalid("the UTC offset is missing".into()))?;
        let timestamp = offset
            .to_timestamp(pieces.date().to_datetime(time))
            .map_err(|e| invalid(e.to_string()))?;
        Ok(Self { timestamp, offset })
    }
}

/// The error returned when a string is not an RFC 3339 date-time with a UTC
/// offset.
///
/// The input itself is not included, because it may be health data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseOffsetDateTimeError {
    input_len: usize,
    reason: String,
}

impl fmt::Display for ParseOffsetDateTimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "expected an RFC 3339 date-time with a UTC offset such as \
             `2026-11-01T00:00:00+09:00`, got a {}-byte string that is not one: {}",
            self.input_len, self.reason
        )
    }
}

impl std::error::Error for ParseOffsetDateTimeError {}

impl serde::Serialize for OffsetDateTime {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for OffsetDateTime {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl serde::de::Visitor<'_> for Visitor {
            type Value = OffsetDateTime;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an RFC 3339 date-time string with a UTC offset")
            }

            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                v.parse().map_err(E::custom)
            }
        }
        deserializer.deserialize_str(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::tz::offset;

    fn parse(s: &str) -> OffsetDateTime {
        s.parse().unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    #[test]
    fn parses_localized_form_with_fractional_seconds() {
        let t = parse("2026-11-01T00:00:00.000+00:00");
        assert_eq!(t.timestamp(), "2026-11-01T00:00:00Z".parse().unwrap());
        assert_eq!(t.offset(), Offset::UTC);
    }

    #[test]
    fn parses_local_form_without_fractional_seconds() {
        let t = parse("2026-11-01T00:00:00+00:00");
        assert_eq!(t.timestamp(), "2026-11-01T00:00:00Z".parse().unwrap());
    }

    #[test]
    fn parses_positive_offset() {
        let t = parse("2026-11-01T07:30:00.000+09:00");
        assert_eq!(t.offset(), offset(9));
        assert_eq!(t.timestamp(), "2026-10-31T22:30:00Z".parse().unwrap());
    }

    #[test]
    fn parses_negative_half_hour_offset() {
        let t = parse("2026-11-01T00:00:00-03:30");
        assert_eq!(t.offset().seconds(), -(3 * 3600 + 30 * 60));
        assert_eq!(t.timestamp(), "2026-11-01T03:30:00Z".parse().unwrap());
    }

    #[test]
    fn parses_zulu_as_utc() {
        let t = parse("2026-11-01T00:00:00Z");
        assert_eq!(t.offset(), Offset::UTC);
        assert_eq!(t.to_string(), "2026-11-01T00:00:00+00:00");
    }

    #[test]
    fn keeps_non_zero_fractional_seconds() {
        let t = parse("2026-11-01T00:00:00.250+09:00");
        assert_eq!(t.to_string(), "2026-11-01T00:00:00.25+09:00");
    }

    #[test]
    fn formats_with_numeric_offset() {
        assert_eq!(
            parse("2026-11-01T00:00:00.000+00:00").to_string(),
            "2026-11-01T00:00:00+00:00"
        );
        assert_eq!(
            parse("2026-11-01T00:00:00-03:30").to_string(),
            "2026-11-01T00:00:00-03:30"
        );
    }

    #[test]
    fn display_round_trips() {
        for s in [
            "2026-11-01T00:00:00.000+00:00",
            "2026-11-01T00:00:00+09:00",
            "2026-11-01T00:00:00-03:30",
            "2026-11-01T00:00:00Z",
            "2026-11-01T23:59:59.999+14:00",
        ] {
            let t = parse(s);
            assert_eq!(parse(&t.to_string()), t, "{s}");
        }
    }

    #[test]
    fn serde_round_trips() {
        let t = parse("2026-11-01T07:30:00.000+09:00");
        let json = serde_json::to_string(&t).unwrap();
        assert_eq!(json, r#""2026-11-01T07:30:00+09:00""#);
        let back: OffsetDateTime = serde_json::from_str(&json).unwrap();
        assert_eq!(back, t);
    }

    #[test]
    fn rejects_garbage() {
        for s in [
            "",
            "garbage",
            "2026-11-01",
            "2026-11-01T00:00:00",
            "2026-11-01T00:00:00+09:00[Asia/Tokyo]",
            "2026-11-01T00:00:00+09:00 trailing",
            "2026-13-01T00:00:00+00:00",
        ] {
            assert!(s.parse::<OffsetDateTime>().is_err(), "accepted {s:?}");
        }
        assert!(serde_json::from_str::<OffsetDateTime>("17").is_err());
    }

    #[test]
    fn parse_error_does_not_echo_input() {
        let err = "secret-value".parse::<OffsetDateTime>().unwrap_err();
        assert!(!err.to_string().contains("secret-value"), "{err}");
        assert!(!format!("{err:?}").contains("secret-value"));
    }

    #[test]
    fn equality_considers_offset() {
        let a = parse("2026-11-01T09:00:00+09:00");
        let b = parse("2026-11-01T00:00:00+00:00");
        assert_eq!(a.timestamp(), b.timestamp());
        assert_ne!(a, b);
        assert!(b < parse("2026-11-01T00:00:01+00:00"));
    }

    #[test]
    fn converts_to_fixed_offset_zoned_datetime() {
        let z = parse("2026-11-01T07:30:00+09:00").to_zoned_datetime();
        assert_eq!(z.hour(), 7);
        assert_eq!(z.offset(), offset(9));
    }
}

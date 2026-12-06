//! Response types, one per Oura schema.
//!
//! Every struct keeps fields this crate does not know in
//! [`extra()`](DailySleep::extra), and every string enum keeps values it does
//! not know in an `Unknown(`[`UnknownValue`](crate::UnknownValue)`)` variant,
//! so new fields and values from Oura never break parsing and survive
//! re-serialization.
//!
//! What does not round-trip exactly through `Deserialize` then `Serialize`:
//! an absent optional field is written back as `null`, and date-time strings
//! are written in a normalized but equivalent form (for example
//! `2026-11-01T00:00:00.000Z` becomes `2026-11-01T00:00:00Z`).
//!
//! # Serialized form
//!
//! `Serialize` writes every field the struct declares, a `None` as `null`
//! (fields are never skipped), followed by the unknown fields kept in
//! `extra`. This is frozen: a 1.x release will not start omitting `null`
//! fields, so consumers of the serialized JSON can rely on every declared
//! key being present.

/// Generates a string enum: the listed variants, an `Unknown(UnknownValue)`
/// variant for values this crate does not know, `as_str`, `Display`,
/// `FromStr` (infallible), `From<&str>`, and `Serialize`/`Deserialize` through
/// the string, so unknown values round-trip unchanged.
macro_rules! string_enum {
    (
        $(#[$meta:meta])*
        pub enum $name:ident {
            $(
                $(#[$variant_meta:meta])*
                $variant:ident = $value:literal,
            )*
        }
    ) => {
        $(#[$meta])*
        ///
        /// Values this version of the crate does not know parse to `Unknown`.
        /// A value that is `Unknown` today may become a named variant in a
        /// minor release, so to stay compatible across releases compare
        /// [`as_str`](Self::as_str) rather than the value inside `Unknown`.
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum $name {
            $(
                $(#[$variant_meta])*
                $variant,
            )*
            /// A value this version of the crate does not know, kept verbatim.
            ///
            /// Only parsing produces it, and never for one of the known values.
            Unknown($crate::UnknownValue),
        }

        impl $name {
            /// The value as Oura spells it.
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $value,)*
                    Self::Unknown(value) => value.as_str(),
                }
            }

            /// Every known value, for tests of the parsing invariant.
            #[cfg(test)]
            #[allow(dead_code)]
            pub(crate) const KNOWN: &'static [&'static str] = &[$($value),*];
        }

        impl ::std::convert::From<&str> for $name {
            fn from(value: &str) -> Self {
                match value {
                    $($value => Self::$variant,)*
                    other => Self::Unknown($crate::UnknownValue::new(other)),
                }
            }
        }

        impl ::std::str::FromStr for $name {
            type Err = ::std::convert::Infallible;

            fn from_str(value: &str) -> ::std::result::Result<Self, Self::Err> {
                Ok(Self::from(value))
            }
        }

        impl ::std::fmt::Display for $name {
            fn fmt(&self, f: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl ::serde::Serialize for $name {
            fn serialize<S: ::serde::Serializer>(
                &self,
                serializer: S,
            ) -> ::std::result::Result<S::Ok, S::Error> {
                serializer.serialize_str(self.as_str())
            }
        }

        impl<'de> ::serde::Deserialize<'de> for $name {
            fn deserialize<D: ::serde::Deserializer<'de>>(
                deserializer: D,
            ) -> ::std::result::Result<Self, D::Error> {
                let value = <::std::string::String as ::serde::Deserialize>::deserialize(deserializer)?;
                Ok(Self::from(value.as_str()))
            }
        }
    };
}

/// Adds the `extra()` accessor for the private `extra` field that collects
/// unknown JSON fields.
macro_rules! impl_extra {
    ($($name:ident),* $(,)?) => {
        $(
            impl $name {
                /// Fields Oura sent that this version of the crate does not
                /// know, kept verbatim. They are written back on `Serialize`.
                pub fn extra(&self) -> &::serde_json::Map<::std::string::String, ::serde_json::Value> {
                    &self.extra
                }
            }
        )*
    };
}

// Path-based access for models defined outside this module (`webhook`).
pub(crate) use {impl_extra, string_enum};

/// Implements [`Document`](crate::Document) for a model whose day is the
/// required `Date` field `$day`.
macro_rules! document {
    ($name:ident, $path:literal, $day:ident) => {
        impl crate::endpoint::sealed::Sealed for $name {}
        impl crate::Document for $name {
            const PATH: &'static str = $path;
            const DAY_FIELD: &'static str = stringify!($day);

            fn day(&self) -> ::jiff::civil::Date {
                self.$day
            }
        }
    };
}

/// Implements [`Sample`](crate::Sample) for a model.
macro_rules! sample {
    ($name:ident, $path:literal) => {
        impl crate::endpoint::sealed::Sealed for $name {}
        impl crate::Sample for $name {
            const PATH: &'static str = $path;

            fn timestamp(&self) -> ::jiff::Timestamp {
                self.timestamp
            }
        }
    };
}

/// Implements [`Record`](crate::Record) for a model.
macro_rules! record {
    ($name:ident, $path:literal) => {
        impl crate::endpoint::sealed::Sealed for $name {}
        impl crate::Record for $name {
            const PATH: &'static str = $path;
        }
    };
}

mod daily_activity;
mod daily_cardiovascular_age;
mod daily_readiness;
mod daily_resilience;
mod daily_sleep;
mod daily_spo2;
mod daily_stress;
mod enhanced_tag;
mod heart_rate;
mod personal_info;
mod rest_mode_period;
mod ring_battery_level;
mod ring_configuration;
mod session;
mod sleep;
mod sleep_time;
mod tag;
mod time_series;
mod vo2_max;
mod workout;

pub use daily_activity::{ActivityContributors, DailyActivity};
pub use daily_cardiovascular_age::DailyCardiovascularAge;
pub use daily_readiness::{DailyReadiness, ReadinessContributors};
pub use daily_resilience::{DailyResilience, ResilienceContributors, ResilienceLevel};
pub use daily_sleep::{DailySleep, SleepContributors};
pub use daily_spo2::{DailySpo2, Spo2AggregatedValues};
pub use daily_stress::{DailyStress, DailyStressSummary};
pub use enhanced_tag::EnhancedTag;
pub use heart_rate::{HeartRate, HeartRateSource};
pub use personal_info::PersonalInfo;
pub use rest_mode_period::{RestModeEpisode, RestModePeriod};
pub use ring_battery_level::RingBatteryLevel;
pub use ring_configuration::{RingColor, RingConfiguration, RingDesign, RingHardwareType};
pub use session::{Session, SessionMood, SessionType};
pub use sleep::{Sleep, SleepAlgorithmVersion, SleepAnalysisReason, SleepReadiness, SleepType};
pub use sleep_time::{SleepTime, SleepTimeRecommendation, SleepTimeStatus, SleepTimeWindow};
pub use tag::Tag;
pub use time_series::TimeSeries;
pub use vo2_max::Vo2Max;
pub use workout::{Workout, WorkoutIntensity, WorkoutSource};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_enum_round_trips_known_values() {
        for (value, variant) in [
            ("awake", HeartRateSource::Awake),
            ("workout", HeartRateSource::Workout),
            ("rest", HeartRateSource::Rest),
            ("sleep", HeartRateSource::Sleep),
            ("live", HeartRateSource::Live),
            ("session", HeartRateSource::Session),
        ] {
            assert_eq!(HeartRateSource::from(value), variant);
            assert_eq!(variant.as_str(), value);
            assert_eq!(variant.to_string(), value);
            let json = format!("\"{value}\"");
            assert_eq!(
                serde_json::from_str::<HeartRateSource>(&json).unwrap(),
                variant
            );
            assert_eq!(serde_json::to_string(&variant).unwrap(), json);
        }
    }

    #[test]
    fn string_enum_keeps_unknown_values() {
        let parsed: HeartRateSource = serde_json::from_str("\"meditation\"").unwrap();
        let HeartRateSource::Unknown(value) = &parsed else {
            panic!("{parsed:?} is not Unknown");
        };
        assert_eq!(value.as_str(), "meditation");
        assert_eq!(value.to_string(), "meditation");
        assert_eq!(AsRef::<str>::as_ref(value), "meditation");
        assert_eq!(parsed.as_str(), "meditation");
        assert_eq!(serde_json::to_string(&parsed).unwrap(), "\"meditation\"");
        assert_eq!("meditation".parse::<HeartRateSource>().unwrap(), parsed);
        assert_eq!(HeartRateSource::from("meditation"), parsed);
    }

    /// Every way of parsing a known value gives its named variant, never
    /// `Unknown`: `Unknown` cannot be built by hand, so this is what keeps
    /// `X::Unknown(..) != X::Known` from ever hiding equal values.
    fn assert_known_values_never_unknown<E>(known: &[&str])
    where
        E: for<'a> From<&'a str>
            + std::str::FromStr
            + serde::de::DeserializeOwned
            + std::fmt::Debug
            + PartialEq,
        <E as std::str::FromStr>::Err: std::fmt::Debug,
    {
        assert!(!known.is_empty());
        for value in known {
            let parsed = E::from(*value);
            let debug = format!("{parsed:?}");
            assert!(!debug.starts_with("Unknown"), "{value:?} parsed to {debug}");
            assert_eq!(value.parse::<E>().unwrap(), parsed);
            assert_eq!(
                serde_json::from_value::<E>(serde_json::Value::from(*value)).unwrap(),
                parsed
            );
        }
    }

    #[test]
    fn known_values_never_parse_to_unknown() {
        use crate::webhook::{DataType, Operation};
        assert_known_values_never_unknown::<ResilienceLevel>(ResilienceLevel::KNOWN);
        assert_known_values_never_unknown::<DailyStressSummary>(DailyStressSummary::KNOWN);
        assert_known_values_never_unknown::<HeartRateSource>(HeartRateSource::KNOWN);
        assert_known_values_never_unknown::<RingColor>(RingColor::KNOWN);
        assert_known_values_never_unknown::<RingDesign>(RingDesign::KNOWN);
        assert_known_values_never_unknown::<RingHardwareType>(RingHardwareType::KNOWN);
        assert_known_values_never_unknown::<SessionType>(SessionType::KNOWN);
        assert_known_values_never_unknown::<SessionMood>(SessionMood::KNOWN);
        assert_known_values_never_unknown::<SleepAlgorithmVersion>(SleepAlgorithmVersion::KNOWN);
        assert_known_values_never_unknown::<SleepAnalysisReason>(SleepAnalysisReason::KNOWN);
        assert_known_values_never_unknown::<SleepType>(SleepType::KNOWN);
        assert_known_values_never_unknown::<SleepTimeRecommendation>(
            SleepTimeRecommendation::KNOWN,
        );
        assert_known_values_never_unknown::<SleepTimeStatus>(SleepTimeStatus::KNOWN);
        assert_known_values_never_unknown::<WorkoutIntensity>(WorkoutIntensity::KNOWN);
        assert_known_values_never_unknown::<WorkoutSource>(WorkoutSource::KNOWN);
        assert_known_values_never_unknown::<Operation>(Operation::KNOWN);
        assert_known_values_never_unknown::<DataType>(DataType::KNOWN);
        assert_known_values_never_unknown::<crate::OAuthErrorCode>(crate::OAuthErrorCode::KNOWN);
    }

    #[test]
    fn absent_optional_fields_serialize_as_null_before_extra_fields() {
        let parsed: DailySleep = serde_json::from_str(
            r#"{"id":"s1","contributors":{"timing":90},"day":"2026-11-01",
                "timestamp":"2026-11-01T00:00:00+09:00","new_field":1}"#,
        )
        .unwrap();
        assert_eq!(
            serde_json::to_string(&parsed).unwrap(),
            concat!(
                r#"{"id":"s1","contributors":{"deep_sleep":null,"efficiency":null,"#,
                r#""latency":null,"rem_sleep":null,"restfulness":null,"timing":90,"#,
                r#""total_sleep":null},"day":"2026-11-01","score":null,"#,
                r#""timestamp":"2026-11-01T00:00:00+09:00","new_field":1}"#
            )
        );
    }

    #[test]
    fn string_enum_rejects_non_strings() {
        assert!(serde_json::from_str::<HeartRateSource>("1").is_err());
    }
}

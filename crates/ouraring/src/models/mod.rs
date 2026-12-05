//! Response types, one per Oura schema.
//!
//! Every struct keeps fields this crate does not know in
//! [`extra()`](DailySleep::extra), and every string enum keeps values it does
//! not know in an `Unknown(String)` variant, so new fields and values from
//! Oura never break parsing and survive re-serialization.
//!
//! What does not round-trip exactly through `Deserialize` then `Serialize`:
//! an absent optional field is written back as `null`, and date-time strings
//! are written in a normalized but equivalent form (for example
//! `2026-11-01T00:00:00.000Z` becomes `2026-11-01T00:00:00Z`).

/// Generates a string enum: the listed variants, an `Unknown(String)` variant
/// for values this crate does not know, `as_str`, `Display`, `FromStr`
/// (infallible), `From<&str>`, and `Serialize`/`Deserialize` through the
/// string, so unknown values round-trip unchanged.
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
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum $name {
            $(
                $(#[$variant_meta])*
                $variant,
            )*
            /// A value this version of the crate does not know, kept verbatim.
            ///
            /// Never holds one of the known values when produced by parsing.
            Unknown(String),
        }

        impl $name {
            /// The value as Oura spells it.
            pub fn as_str(&self) -> &str {
                match self {
                    $(Self::$variant => $value,)*
                    Self::Unknown(value) => value,
                }
            }
        }

        impl ::std::convert::From<&str> for $name {
            fn from(value: &str) -> Self {
                match value {
                    $($value => Self::$variant,)*
                    other => Self::Unknown(other.to_owned()),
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

/// Implements [`Document`](crate::Document) for a model.
macro_rules! document {
    ($name:ident, $path:literal) => {
        impl crate::endpoint::sealed::Sealed for $name {}
        impl crate::Document for $name {
            const PATH: &'static str = $path;
        }
    };
}

/// Implements [`Sample`](crate::Sample) for a model.
macro_rules! sample {
    ($name:ident, $path:literal) => {
        impl crate::endpoint::sealed::Sealed for $name {}
        impl crate::Sample for $name {
            const PATH: &'static str = $path;
        }
    };
}

mod daily_sleep;
mod heart_rate;

pub use daily_sleep::{DailySleep, SleepContributors};
pub use heart_rate::{HeartRate, HeartRateSource};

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
        assert_eq!(parsed, HeartRateSource::Unknown("meditation".into()));
        assert_eq!(parsed.as_str(), "meditation");
        assert_eq!(serde_json::to_string(&parsed).unwrap(), "\"meditation\"");
        assert_eq!("meditation".parse::<HeartRateSource>().unwrap(), parsed);
    }

    #[test]
    fn string_enum_rejects_non_strings() {
        assert!(serde_json::from_str::<HeartRateSource>("1").is_err());
    }
}

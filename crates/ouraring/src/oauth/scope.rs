use std::convert::Infallible;
use std::fmt;
use std::str::FromStr;

/// Defines `Scope` with its known values, `as_str`, `From<&str>` and `ALL`.
macro_rules! scopes {
    ($($(#[$meta:meta])* $variant:ident = $value:literal,)+) => {
        /// An OAuth scope: the kind of data an application may read.
        ///
        /// Scopes are requested in [`App::authorize`](super::App::authorize);
        /// the user can still deselect some of them on Oura's consent page.
        ///
        /// Names this version of the crate does not know parse to `Unknown`.
        /// A scope that is `Unknown` today may become a named variant in a
        /// minor release, so to stay compatible across releases compare
        /// [`as_str`](Self::as_str) rather than the value inside `Unknown`.
        #[derive(Debug, Clone, PartialEq, Eq, Hash)]
        #[non_exhaustive]
        pub enum Scope {
            $($(#[$meta])* $variant,)+
            /// A scope this version of the crate does not know.
            ///
            /// Only parsing produces it, and never for one of the known scopes.
            Unknown(crate::UnknownValue),
        }

        impl Scope {
            /// Every scope this crate knows, in the order Oura documents them.
            ///
            /// It grows when a release adds a scope Oura introduced, which is
            /// not a breaking change. A login that asks for `ALL` then asks
            /// for more, so the user sees a different consent screen; pass an
            /// explicit list if what users consent to must stay fixed.
            pub const ALL: &'static [Scope] = &[$(Scope::$variant),+];

            /// The scope as Oura spells it, such as `heartrate`.
            pub fn as_str(&self) -> &str {
                match self {
                    $(Scope::$variant => $value,)+
                    Scope::Unknown(other) => other.as_str(),
                }
            }
        }

        impl From<&str> for Scope {
            fn from(value: &str) -> Self {
                match value {
                    $($value => Scope::$variant,)+
                    other => Scope::Unknown(crate::UnknownValue::new(other)),
                }
            }
        }
    };
}

// Descriptions are the spec's (`components.securitySchemes.OAuth2`).
scopes! {
    /// Email address of the user.
    Email = "email",
    /// Personal information (gender, age, height, weight).
    Personal = "personal",
    /// Daily summaries of sleep, activity and readiness.
    Daily = "daily",
    /// Time series heart rate for users.
    Heartrate = "heartrate",
    /// Summaries for auto-detected and user entered workouts.
    Workout = "workout",
    /// User entered tags.
    Tag = "tag",
    /// Guided and unguided sessions in the Oura app.
    Session = "session",
    /// SpO2 Average recorded during sleep.
    Spo2 = "spo2",
    /// Heart health data.
    HeartHealth = "heart_health",
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Scope {
    type Err = Infallible;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Scope::from(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_lists_the_nine_documented_scopes() {
        let names: Vec<&str> = Scope::ALL.iter().map(Scope::as_str).collect();
        assert_eq!(
            names,
            [
                "email",
                "personal",
                "daily",
                "heartrate",
                "workout",
                "tag",
                "session",
                "spo2",
                "heart_health"
            ]
        );
    }

    #[test]
    fn known_and_unknown_scopes_round_trip() {
        for scope in Scope::ALL {
            assert_eq!(&Scope::from(scope.as_str()), scope);
            assert_eq!(scope.to_string().parse::<Scope>().unwrap(), *scope);
        }
        let unknown = Scope::from("ring_configuration");
        let Scope::Unknown(value) = &unknown else {
            panic!("{unknown:?} is not Unknown");
        };
        assert_eq!(value.as_str(), "ring_configuration");
        assert_eq!(unknown.as_str(), "ring_configuration");
        assert_eq!("ring_configuration".parse::<Scope>().unwrap(), unknown);
    }

    #[test]
    fn known_scope_names_never_parse_to_unknown() {
        for scope in Scope::ALL {
            let parsed = Scope::from(scope.as_str());
            assert!(!matches!(parsed, Scope::Unknown(_)), "{parsed:?}");
            assert_eq!(&parsed, scope);
        }
    }
}

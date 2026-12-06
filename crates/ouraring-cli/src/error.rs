//! The CLI's errors, their messages and exit codes.

use std::fmt;

use ouraring::oauth::Scope;

/// Exit code of a failed command (clap uses 2 for usage errors).
pub const EXIT_FAILURE: u8 = 1;
/// Exit code of a usage error, the same as clap's.
pub const EXIT_USAGE: u8 = 2;

/// Why a command failed. `Display` is the message printed after `ouraring: `.
#[derive(Debug)]
pub enum CliError {
    /// The arguments are wrong (exit code 2).
    Usage(String),
    /// The library failed (exit code 1).
    Oura(ouraring::Error),
    /// Anything else (exit code 1).
    Other(String),
}

impl CliError {
    pub fn usage(message: impl Into<String>) -> Self {
        Self::Usage(message.into())
    }

    pub fn other(message: impl Into<String>) -> Self {
        Self::Other(message.into())
    }

    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) => EXIT_USAGE,
            Self::Oura(_) | Self::Other(_) => EXIT_FAILURE,
        }
    }
}

impl From<ouraring::Error> for CliError {
    fn from(error: ouraring::Error) -> Self {
        Self::Oura(error)
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Usage(message) | Self::Other(message) => f.write_str(message),
            // The library's own remedy talks about running the OAuth flow in
            // code; for the CLI that is one command.
            Self::Oura(ouraring::Error::ReauthRequired { message, .. }) => write!(
                f,
                "not logged in, or the Oura login has expired ({message}); run `ouraring login`"
            ),
            Self::Oura(
                error @ ouraring::Error::Unauthorized {
                    credentials: ouraring::CredentialKind::AccessToken,
                    ..
                },
            ) => {
                write!(f, "{error}; with this CLI, run `ouraring login`")
            }
            Self::Oura(error @ ouraring::Error::InsufficientScope { scope, .. }) => {
                write!(
                    f,
                    "{error}; with this CLI, {}",
                    scope_remedy(scope.as_ref())
                )
            }
            Self::Oura(error) => write!(f, "{error}"),
        }
    }
}

/// The login command that grants `scope`: plain `ouraring login` when its
/// default asks for it, else one that names it with `--scopes`.
fn scope_remedy(scope: Option<&Scope>) -> String {
    match scope {
        Some(scope) if Scope::ALL.contains(scope) => format!(
            "run `ouraring login` (its default scopes include `{scope}`) and keep `{scope}` \
             selected"
        ),
        Some(scope) => {
            let mut names: Vec<&str> = Scope::ALL.iter().map(Scope::as_str).collect();
            names.push(scope.as_str());
            format!(
                "run `ouraring login --scopes {}` and keep `{scope}` selected",
                names.join(",")
            )
        }
        None => "run `ouraring login`, adding the scope Oura names with --scopes if the \
                 default scopes do not include it"
            .to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use ouraring::oauth::{App, MemoryTokenStore, RefreshingTokenSource};
    use ouraring::{ClientSecret, TokenSource as _};

    /// `ouraring::Error` variants cannot be built outside the library, so get
    /// one the way the CLI does: from a call with nothing logged in.
    fn reauth_required() -> ouraring::Error {
        let source = RefreshingTokenSource::new(
            App::new("id", ClientSecret::new("secret"), "http://localhost/cb"),
            MemoryTokenStore::new(),
        );
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(source.access_token())
            .unwrap_err()
    }

    #[test]
    fn usage_errors_exit_2_and_everything_else_1() {
        assert_eq!(CliError::usage("x").exit_code(), 2);
        assert_eq!(CliError::other("x").exit_code(), 1);
        assert_eq!(CliError::from(reauth_required()).exit_code(), 1);
    }

    #[test]
    fn reauth_required_tells_to_run_login() {
        let message = CliError::from(reauth_required()).to_string();
        assert_eq!(
            message,
            "not logged in, or the Oura login has expired (no tokens are stored); \
             run `ouraring login`"
        );
    }

    #[test]
    fn a_missing_scope_names_scopes_only_when_the_default_lacks_it() {
        let default = scope_remedy(Some(&Scope::Stress));
        assert!(default.starts_with("run `ouraring login` ("), "{default}");
        assert!(!default.contains("--scopes "), "{default}");
        let unknown = scope_remedy(Some(&Scope::from("sleep_debt")));
        assert!(
            unknown.starts_with("run `ouraring login --scopes email,personal,"),
            "{unknown}"
        );
        assert!(
            unknown.contains(",ring_configuration,sleep_debt` and keep `sleep_debt` selected"),
            "{unknown}"
        );
        let unnamed = scope_remedy(None);
        assert!(unnamed.contains("with --scopes"), "{unnamed}");
    }

    #[test]
    fn other_library_errors_keep_their_message() {
        let error =
            ouraring::oauth::parse_redirect("error=access_denied&state=s", "s").unwrap_err();
        let expected = error.to_string();
        assert_eq!(CliError::from(error).to_string(), expected);
    }
}

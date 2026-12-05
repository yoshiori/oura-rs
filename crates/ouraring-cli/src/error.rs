//! The CLI's errors, their messages and exit codes.

use std::fmt;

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
            Self::Oura(error) => write!(f, "{error}"),
        }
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
    fn other_library_errors_keep_their_message() {
        let error = ouraring::oauth::parse_redirect("error=access_denied", "s").unwrap_err();
        let expected = error.to_string();
        assert_eq!(CliError::from(error).to_string(), expected);
    }
}

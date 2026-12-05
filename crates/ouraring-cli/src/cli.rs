//! Command-line arguments. The help texts are the user documentation.

use clap::{Parser, Subcommand};
use jiff::civil::Date;

const AFTER_HELP: &str = "\
Configuration:
  The Oura application's credentials come from the environment, else from
  $XDG_CONFIG_HOME/ouraring/client.env (default ~/.config/ouraring/client.env),
  a file of KEY=value lines:
    OURA_CLIENT_ID      the application's client ID (required except with --sandbox)
    OURA_CLIENT_SECRET  the application's client secret (required except with --sandbox)
    OURA_REDIRECT_URI   a redirect URI registered for the application
                        (default http://localhost:8765/callback)
  `ouraring login` stores the tokens in tokens.json in the same directory
  (mode 0600); other commands refresh them as needed.

Output:
  Data goes to stdout as JSON; messages and errors go to stderr.

Exit status:
  0 on success, 1 on failure, 2 on invalid arguments.";

const LIST_AFTER_HELP: &str = "\
Endpoints:
  Daily collections, listed by day (start_date / end_date):
    daily_activity, daily_cardiovascular_age, daily_readiness, daily_resilience,
    daily_sleep, daily_spo2, daily_stress, enhanced_tag, rest_mode_period,
    session, sleep, sleep_time, tag, vO2_max (or vo2_max), workout
  Time series, listed by time: heartrate, ring_battery_level
    The days are whole days in the local time zone, from the start of --since
    to the end of --until, requested in windows of at most 30 days.
  Without a range: ring_configuration (--since/--until are refused)
  A single object: personal_info (not in the sandbox)

Each document is printed as one line of compact JSON (JSON Lines), with every
field Oura sent. personal_info prints its one object.

Examples:
  ouraring list daily_sleep
  ouraring list heartrate --since 2026-11-01 --until 2026-11-03
  ouraring list daily_readiness --since 2026-01-01 | jq .score";

/// Command-line client for the Oura Ring API v2 (unofficial).
#[derive(Debug, Parser)]
#[command(name = "ouraring", version, after_help = AFTER_HELP)]
pub struct Cli {
    /// Use Oura's sandbox, which serves fake data and needs no application
    /// or login (not with login, logout or personal_info)
    #[arg(long, global = true)]
    pub sandbox: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Log in to Oura in a browser and store the tokens
    ///
    /// Opens Oura's authorization page and waits on 127.0.0.1 for the
    /// browser to come back to the redirect URI, which must therefore be an
    /// http://localhost or http://127.0.0.1 URI registered for the
    /// application. With --manual, paste the address of the page the browser
    /// was redirected to instead (for containers and remote shells; that page
    /// may fail to load, only its address matters).
    Login {
        /// Paste the redirect instead of receiving it on a local port
        #[arg(long)]
        manual: bool,

        /// Listen on this port instead of the redirect URI's (when the
        /// redirect URI's port is forwarded to this one)
        #[arg(long, value_name = "PORT", value_parser = clap::value_parser!(u16).range(1..), conflicts_with = "manual")]
        port: Option<u16>,

        /// Request only these scopes, comma-separated [default: all of email,
        /// personal, daily, heartrate, workout, tag, session, spo2]
        #[arg(long, value_name = "SCOPES", value_delimiter = ',')]
        scopes: Vec<String>,

        /// Give up waiting for the redirect after this many seconds
        #[arg(long, value_name = "SECONDS", default_value_t = 300, value_parser = clap::value_parser!(u64).range(1..), conflicts_with = "manual")]
        timeout: u64,
    },

    /// Revoke the stored login at Oura and delete the stored tokens
    ///
    /// The tokens are deleted even if Oura cannot be reached; the command then
    /// reports that the remote revocation failed and exits with status 1.
    Logout,

    /// Print the documents of an endpoint as JSON Lines
    #[command(after_help = LIST_AFTER_HELP)]
    List {
        /// The endpoint, such as daily_sleep or heartrate (see below)
        endpoint: String,

        /// First day, YYYY-MM-DD [default: 7 days before --until]
        #[arg(long, value_name = "DATE", value_parser = parse_date)]
        since: Option<Date>,

        /// Last day, included, YYYY-MM-DD [default: today]
        #[arg(long, value_name = "DATE", value_parser = parse_date)]
        until: Option<Date>,
    },

    /// Print one document by its ID
    ///
    /// Works for the daily collections and ring_configuration; take the ID
    /// from the `id` field of a listed document.
    #[command(
        after_help = "Example:\n  ouraring get daily_sleep 8f9a5221-639e-4a85-81cb-4065ef23f979"
    )]
    Get {
        /// The endpoint, such as daily_sleep
        endpoint: String,

        /// The document's ID
        id: String,
    },

    /// Send a GET request to any API path and print the JSON response
    ///
    /// The path is sent as given (with --sandbox too, so write the sandbox
    /// path yourself). The response is pretty-printed when stdout is a
    /// terminal and compact otherwise.
    #[command(
        after_help = "Example:\n  ouraring raw /v2/usercollection/daily_sleep start_date=2026-11-01 end_date=2026-11-07"
    )]
    Raw {
        /// The path, starting with /v2/
        path: String,

        /// Query parameters
        #[arg(value_name = "KEY=VALUE")]
        params: Vec<String>,
    },
}

/// Parses a date written exactly as `YYYY-MM-DD`.
fn parse_date(value: &str) -> Result<Date, String> {
    let shaped = value.len() == 10
        && value.char_indices().all(|(i, c)| match i {
            4 | 7 => c == '-',
            _ => c.is_ascii_digit(),
        });
    shaped
        .then(|| value.parse::<Date>().ok())
        .flatten()
        .ok_or_else(|| "expected a date written as YYYY-MM-DD, such as 2026-11-01".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory as _;
    use jiff::civil::date;

    #[test]
    fn clap_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn list_help_names_every_endpoint() {
        for endpoint in ouraring::ENDPOINTS {
            assert!(
                LIST_AFTER_HELP.contains(endpoint.name),
                "{} is missing from `list --help`",
                endpoint.name
            );
        }
    }

    #[test]
    fn dates_must_be_yyyy_mm_dd() {
        assert_eq!(parse_date("2026-11-01"), Ok(date(2026, 11, 1)));
        for bad in [
            "20261101",
            "2026-11-1",
            "2026-13-01",
            "2026-02-30",
            "26-11-01",
            "",
            "2026-11-01T00:00",
        ] {
            assert!(parse_date(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn sandbox_flag_is_accepted_before_and_after_the_command() {
        let before = Cli::try_parse_from(["ouraring", "--sandbox", "list", "tag"]).unwrap();
        let after = Cli::try_parse_from(["ouraring", "list", "tag", "--sandbox"]).unwrap();
        assert!(before.sandbox && after.sandbox);
    }

    #[test]
    fn login_options_parse() {
        let cli = Cli::try_parse_from([
            "ouraring",
            "login",
            "--scopes",
            "daily,heartrate",
            "--port",
            "9000",
        ])
        .unwrap();
        let Command::Login {
            manual,
            port,
            scopes,
            timeout,
        } = cli.command
        else {
            panic!("not login");
        };
        assert!(!manual);
        assert_eq!(port, Some(9000));
        assert_eq!(scopes, ["daily", "heartrate"]);
        assert_eq!(timeout, 300);
        assert!(Cli::try_parse_from(["ouraring", "login", "--manual", "--port", "1"]).is_err());
        assert!(Cli::try_parse_from(["ouraring", "login", "--port", "0"]).is_err());
    }
}

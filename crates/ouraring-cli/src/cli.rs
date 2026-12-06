//! Command-line arguments. The help texts are the user documentation.

use std::path::PathBuf;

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
  Data goes to stdout as JSON (sync writes files instead); messages and
  errors go to stderr.

Exit status:
  0 on success, 1 on failure, 2 on invalid arguments.";

const LIST_AFTER_HELP: &str = "\
Endpoints:
  Daily collections, listed by day (the documents of --since to --until):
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
    /// application. That port (8765 with the default redirect URI) must be
    /// free on this machine. With --manual, paste the address of the page the
    /// browser was redirected to instead (for containers, remote shells, or
    /// when the port is taken; that page may fail to load, only its address
    /// matters). A copy that lost the start of the address up to `code=`
    /// (`<code>&state=...`) works too.
    Login {
        /// Paste the redirect instead of receiving it on a local port
        #[arg(long)]
        manual: bool,

        /// Listen on this port instead of the redirect URI's (when the
        /// redirect URI's port is forwarded to this one)
        #[arg(long, value_name = "PORT", value_parser = clap::value_parser!(u16).range(1..), conflicts_with = "manual")]
        port: Option<u16>,

        /// Request only these scopes, comma-separated [default: email,
        /// personal, daily, heartrate, workout, tag, session, spo2,
        /// heart_health, stress, ring_configuration]. A name this version
        /// does not know is requested
        /// as it is, with a warning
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

        /// First day, YYYY-MM-DD [default: 6 days before --until, so 7 days are listed]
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

    /// Keep a local copy of your Oura data as JSON Lines files
    ///
    /// Fetches what is new since the last run and merges it into the files
    /// under --out, for other tools to read. Safe to run from a timer, to
    /// interrupt, and to run twice at once. Prints nothing on stdout; one
    /// line per endpoint and a summary go to stderr.
    #[command(after_help = SYNC_AFTER_HELP)]
    Sync {
        /// The directory to keep the files in (created if missing)
        #[arg(long, value_name = "DIR")]
        out: PathBuf,

        /// First day to fetch, YYYY-MM-DD. Required when an endpoint has
        /// nothing stored yet and with --full; on later runs it can only move
        /// the start earlier (backfill)
        #[arg(long, value_name = "DATE", value_parser = parse_date)]
        since: Option<Date>,

        /// Sync only these endpoints, comma-separated [default: all but
        /// personal_info]
        #[arg(long, value_name = "NAMES", value_delimiter = ',')]
        endpoints: Vec<String>,

        /// Ignore what is stored and refetch everything from --since (still
        /// merged by ID, so nothing stored before --since is lost)
        #[arg(long, requires = "since")]
        full: bool,

        /// Print nothing when every endpoint succeeds (failures are still
        /// reported)
        #[arg(long, short)]
        quiet: bool,
    },

    /// Check the typed models against real responses (maintainer tool)
    ///
    /// Fetches every endpoint over the range, decodes each document into
    /// its model and prints a Markdown report of where they disagree:
    /// decode failures, unknown fields, unknown enum values, how often each
    /// field is set, and probes of the API's behaviour. The report holds no
    /// response value (only paths, JSON types, counts, and unknown enum
    /// values that look like tokens), so it can be shared. Exits with 0 only
    /// if every document fits its model.
    #[command(hide = true)]
    Verify {
        /// First day, YYYY-MM-DD (the account's first day, to check all of it)
        #[arg(long, value_name = "DATE", value_parser = parse_date)]
        since: Date,

        /// Last day, included, YYYY-MM-DD [default: today]
        #[arg(long, value_name = "DATE", value_parser = parse_date)]
        until: Option<Date>,

        /// Check only these endpoints, comma-separated [default: all]
        #[arg(long, value_name = "NAMES", value_delimiter = ',')]
        endpoints: Vec<String>,

        /// Also write the report as JSON to this file (mode 0600)
        #[arg(long, value_name = "FILE")]
        report: Option<PathBuf>,
    },
}

const SYNC_AFTER_HELP: &str = "\
Files (directories 0700, files 0600):
  <DIR>/<endpoint>.jsonl          daily collections and ring_configuration:
                                  one document per line, one line per `id`,
                                  sorted by day (start_day for enhanced_tag
                                  and rest_mode_period) then id;
                                  ring_configuration by id
  <DIR>/heartrate/YYYY-MM-DD.jsonl  time series, one file per UTC day,
  <DIR>/ring_battery_level/...      one line per timestamp (heartrate: per
                                    timestamp and source), sorted by them
  File names use Oura's spelling (vO2_max.jsonl). Each line is the document
  as Oura sent it, as compact JSON with sorted keys, unknown fields included
  and numbers spelled exactly as Oura sent them.

What is fetched:
  Every endpoint but personal_info, which is never synced: it is personal
  identifying data (`ouraring list personal_info` prints it).
  First run: from --since through today. Later runs: from 7 days before the
  newest stored day (series: 2 UTC days before the newest day file) through
  today, because Oura revises recent days. ring_configuration is fetched
  whole every time. A refetched document replaces the stored one with the
  same id; a series day is replaced by what Oura now has for it, while
  samples outside the requested time stay.

Safety:
  Every file is replaced atomically (written to a temporary file, flushed,
  renamed), so readers always see a complete file. A run holds a lock on
  <DIR>/.ouraring-sync.lock; a second run fails at once instead of waiting.
  An endpoint that fails (missing scope, corrupt stored line) is reported
  and its files are left as they were; the others still sync and the exit
  status is 1. Oura's rate limit or a rejected login stops the run.

Examples:
  ouraring sync --out ~/oura --since 2026-01-01   # first run
  ouraring sync --out ~/oura --quiet              # daily, from a timer
  ouraring sync --out ~/oura --endpoints daily_readiness,heartrate";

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
    fn sync_options_parse_and_full_requires_since() {
        let cli = Cli::try_parse_from([
            "ouraring",
            "sync",
            "--out",
            "/data/oura",
            "--endpoints",
            "daily_sleep,heartrate",
            "--since",
            "2026-11-01",
            "--full",
            "-q",
        ])
        .unwrap();
        let Command::Sync {
            out,
            since,
            endpoints,
            full,
            quiet,
        } = cli.command
        else {
            panic!("not sync");
        };
        assert_eq!(out, PathBuf::from("/data/oura"));
        assert_eq!(since, Some(date(2026, 11, 1)));
        assert_eq!(endpoints, ["daily_sleep", "heartrate"]);
        assert!(full && quiet);
        assert!(Cli::try_parse_from(["ouraring", "sync", "--out", "x", "--full"]).is_err());
        assert!(Cli::try_parse_from(["ouraring", "sync"]).is_err());
    }

    #[test]
    fn sync_help_names_personal_info_as_never_synced() {
        assert!(SYNC_AFTER_HELP.contains("personal_info, which is never synced"));
    }

    #[test]
    fn verify_is_hidden_and_requires_since() {
        let help = Cli::command().render_help().to_string();
        assert!(!help.contains("verify"), "{help}");
        assert!(Cli::try_parse_from(["ouraring", "verify"]).is_err());
        let cli = Cli::try_parse_from([
            "ouraring",
            "verify",
            "--since",
            "2023-01-01",
            "--endpoints",
            "heartrate,tag",
            "--report",
            "r.json",
        ])
        .unwrap();
        let Command::Verify {
            since,
            until,
            endpoints,
            report,
        } = cli.command
        else {
            panic!("not verify");
        };
        assert_eq!(since, date(2023, 1, 1));
        assert_eq!(until, None);
        assert_eq!(endpoints, ["heartrate", "tag"]);
        assert_eq!(report, Some(PathBuf::from("r.json")));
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

    #[test]
    fn login_help_names_every_default_scope() {
        let mut command = Cli::command();
        let help = command
            .find_subcommand_mut("login")
            .unwrap()
            .render_long_help()
            .to_string();
        let default = help
            .split("[default: ")
            .nth(1)
            .and_then(|rest| rest.split(']').next())
            .unwrap_or_else(|| panic!("no default scopes in {help}"));
        let listed: Vec<&str> = default.split(',').map(str::trim).collect();
        let all: Vec<&str> = ouraring::oauth::Scope::ALL
            .iter()
            .map(ouraring::oauth::Scope::as_str)
            .collect();
        assert_eq!(listed, all, "{help}");
    }
}

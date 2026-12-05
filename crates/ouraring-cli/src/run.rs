//! Dispatches a parsed command line.

use std::io::{BufRead, Write};
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use ouraring::Client;

use crate::cli::{Cli, Command};
use crate::config::{self, Env};
use crate::connect;
use crate::data;
use crate::error::CliError;
use crate::login::{self, LoginOptions};
use crate::plan::{self, Days};
use crate::sync;
use crate::verify;

/// What the commands need from the outside world, captured once in `main`.
#[derive(Debug, Clone)]
pub struct Context {
    pub env: Env,
    pub today: Date,
    pub now: Timestamp,
    pub tz: TimeZone,
    /// Whether stdout is a terminal: single documents are pretty-printed then.
    pub pretty: bool,
}

/// Standard streams, injectable for tests.
pub struct Io<'a> {
    pub stdout: &'a mut dyn Write,
    pub stderr: &'a mut dyn Write,
    pub stdin: &'a mut dyn BufRead,
}

pub async fn run(cli: Cli, ctx: &Context, io: Io<'_>) -> Result<(), CliError> {
    let Io {
        stdout,
        stderr,
        stdin,
    } = io;
    match cli.command {
        Command::Login {
            manual,
            port,
            scopes,
            timeout,
        } => {
            refuse_in_sandbox(cli.sandbox, "login")?;
            let config = load_config(&ctx.env, stderr)?;
            let options = LoginOptions {
                manual,
                port,
                scopes,
                timeout: Duration::from_secs(timeout),
            };
            login::login(&config, &ctx.env, &options, stdin, stderr).await
        }
        Command::Logout => {
            refuse_in_sandbox(cli.sandbox, "logout")?;
            let config = load_config(&ctx.env, stderr)?;
            login::logout(&config, &ctx.env, stderr).await
        }
        Command::List {
            endpoint,
            since,
            until,
        } => {
            let plan = plan::plan_list(
                &endpoint,
                Days { since, until },
                cli.sandbox,
                ctx.today,
                &ctx.tz,
            )?;
            let client = client(cli.sandbox, &ctx.env, stderr)?;
            data::list(&client, &plan, stdout).await
        }
        Command::Get { endpoint, id } => {
            let path = plan::plan_get(&endpoint, &id, cli.sandbox)?;
            let client = client(cli.sandbox, &ctx.env, stderr)?;
            data::get(&client, &path, &Vec::new(), stdout, ctx.pretty).await
        }
        Command::Raw { path, params } => {
            let (path, query) = plan::plan_raw(&path, &params)?;
            let client = client(cli.sandbox, &ctx.env, stderr)?;
            data::get(&client, &path, &query, stdout, ctx.pretty).await
        }
        Command::Sync {
            out,
            since,
            endpoints,
            full,
            quiet,
        } => {
            // Usage errors first, before the directory is created or locked.
            let targets = sync::plan::select(&endpoints)?;
            let today = sync::plan::Today::at(ctx.now, &ctx.tz);
            let options = sync::plan::Options { since, full };
            sync::plan::check_options(options, today)?;
            let out = sync::open(&out)?;
            let planned = sync::prepare(&out, &targets, options, today)?;
            let client = client(cli.sandbox, &ctx.env, stderr)?;
            sync::run(&client, &out, planned, cli.sandbox, quiet, stderr).await
        }
        Command::Verify {
            since,
            until,
            endpoints,
            report,
        } => {
            let until = until.unwrap_or(ctx.today);
            if since > until {
                return Err(CliError::usage(format!(
                    "--since {since} is after --until {until}; pass a start day on or before \
                     the end day"
                )));
            }
            let options = verify::Options {
                since,
                until,
                endpoints: verify::select(&endpoints)?,
                sandbox: cli.sandbox,
            };
            let client = client(cli.sandbox, &ctx.env, stderr)?;
            verify::run(
                &client,
                &options,
                &ctx.tz,
                report.as_deref(),
                stdout,
                stderr,
            )
            .await
        }
    }
}

fn refuse_in_sandbox(sandbox: bool, command: &str) -> Result<(), CliError> {
    if sandbox {
        return Err(CliError::usage(format!(
            "the sandbox needs no login, so `{command}` does not take --sandbox"
        )));
    }
    Ok(())
}

fn load_config(env: &Env, stderr: &mut dyn Write) -> Result<config::Config, CliError> {
    let config = config::load(env)?;
    for warning in &config.warnings {
        let _ = writeln!(stderr, "ouraring: {warning}");
    }
    Ok(config)
}

fn client(sandbox: bool, env: &Env, stderr: &mut dyn Write) -> Result<Client, CliError> {
    if sandbox {
        return connect::sandbox_client(env);
    }
    let config = load_config(env, stderr)?;
    connect::client(&config, env)
}

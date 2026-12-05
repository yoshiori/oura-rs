//! `ouraring login` and `ouraring logout`.

use std::io::{BufRead, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use ouraring::oauth::{
    App, AuthorizationRequest, FileTokenStore, Scope, TokenStore as _, parse_redirect,
};
use tokio::net::TcpListener;

use crate::callback::{parse_loopback_redirect, respond, wait_for_callback};
use crate::config::{Config, Env, NO_BROWSER};
use crate::connect;
use crate::error::CliError;

/// Oura's answer when revoking a token that is already invalid.
const INVALID_TOKEN: &str = "invalid_token";
const LOCK_SUFFIX: &str = ".lock";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginOptions {
    pub manual: bool,
    pub port: Option<u16>,
    pub scopes: Vec<String>,
    pub timeout: Duration,
}

/// The scopes to request: every known scope unless some are named.
pub fn parse_scopes(names: &[String]) -> Result<Vec<Scope>, CliError> {
    if names.is_empty() {
        return Ok(Scope::ALL.to_vec());
    }
    names
        .iter()
        .map(|name| match Scope::from(name.trim()) {
            Scope::Unknown(_) => {
                let known: Vec<&str> = Scope::ALL.iter().map(Scope::as_str).collect();
                Err(CliError::usage(format!(
                    "unknown scope {name:?}; known scopes: {}",
                    known.join(", ")
                )))
            }
            scope => Ok(scope),
        })
        .collect()
}

pub async fn login(
    config: &Config,
    env: &Env,
    options: &LoginOptions,
    input: &mut dyn BufRead,
    stderr: &mut dyn Write,
) -> Result<(), CliError> {
    let scopes = parse_scopes(&options.scopes)?;
    let app = connect::app(config, env)?;
    let store = FileTokenStore::new(config.token_file());
    if options.manual {
        let request = app.authorize(&scopes)?;
        let _ = writeln!(
            stderr,
            "Open this URL in a browser and approve access:\n\n{}\n\n\
             Then paste the address of the page the browser was sent to (it may fail to load):",
            request.url()
        );
        let mut redirect = String::new();
        input.read_line(&mut redirect).map_err(|e| {
            CliError::other(format!(
                "could not read the redirect from standard input ({e})"
            ))
        })?;
        if redirect.trim().is_empty() {
            return Err(CliError::other(
                "no redirect was pasted; run `ouraring login --manual` again and paste the \
                 address the browser was sent to",
            ));
        }
        finish(&app, &request, &redirect, &store).await?;
    } else {
        let redirect = parse_loopback_redirect(app.redirect_uri())?;
        let port = options.port.unwrap_or(redirect.port);
        // Listen before showing the URL, so a busy port fails before the user
        // approves anything.
        let listener = TcpListener::bind(("127.0.0.1", port)).await.map_err(|e| {
            CliError::other(format!(
                "could not listen on 127.0.0.1:{port} ({e}); stop whatever uses the port, \
                 pass --port, or run `ouraring login --manual`"
            ))
        })?;
        let request = app.authorize(&scopes)?;
        let _ = writeln!(
            stderr,
            "Open this URL in a browser and approve access:\n\n{}\n",
            request.url()
        );
        if env.get(NO_BROWSER).is_none() && !open_browser(request.url()) {
            let _ = writeln!(stderr, "(Could not open a browser; open the URL yourself.)");
        }
        let _ = writeln!(
            stderr,
            "Waiting for the redirect to {} on 127.0.0.1:{port} ...",
            redirect.path
        );
        let (mut stream, query) =
            wait_for_callback(&listener, &redirect.path, options.timeout).await?;
        let result = finish(&app, &request, &query, &store).await;
        let (status, page) = match result {
            Ok(()) => ("200 OK", "Logged in to Oura. You can close this tab.\n"),
            Err(_) => (
                "400 Bad Request",
                "The Oura login failed. See the terminal for details.\n",
            ),
        };
        respond(&mut stream, status, page).await;
        result?;
    }
    let _ = writeln!(
        stderr,
        "Logged in. Tokens saved to {}",
        store.path().display()
    );
    Ok(())
}

/// Checks the redirect against this login, exchanges the code and saves the
/// tokens.
async fn finish(
    app: &App,
    request: &AuthorizationRequest,
    redirect: &str,
    store: &FileTokenStore,
) -> Result<(), CliError> {
    let code = parse_redirect(redirect, request.state())?;
    let tokens = app.exchange_code(&code, request.pkce_verifier()).await?;
    store.save(&tokens).await?;
    Ok(())
}

/// Best effort: starts the platform's URL opener without waiting for it.
fn open_browser(url: &str) -> bool {
    let mut command = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        // Not `cmd /c start`: cmd would split the URL at its `&`s.
        let mut command = Command::new("rundll32");
        command.arg("url.dll,FileProtocolHandler");
        command
    } else {
        Command::new("xdg-open")
    };
    command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

pub async fn logout(config: &Config, env: &Env, stderr: &mut dyn Write) -> Result<(), CliError> {
    let path = config.token_file();
    let revoked = revoke(config, env, &FileTokenStore::new(&path)).await;
    // Delete whatever happened remotely: a stored login that is meant to be
    // gone must not stay usable on this machine.
    delete_token_files(&path)?;
    match revoked {
        Ok(false) => {
            let _ = writeln!(stderr, "Not logged in; nothing to revoke.");
            Ok(())
        }
        Ok(true) => {
            let _ = writeln!(
                stderr,
                "Logged out: revoked the login at Oura and deleted {}",
                path.display()
            );
            Ok(())
        }
        Err(e) => Err(CliError::other(format!(
            "deleted {}, but revoking the login at Oura failed: {e}; to be sure the old login \
             is unusable, remove the application's access in your Oura account settings",
            path.display()
        ))),
    }
}

/// Revokes the stored access token. `Ok(false)` if nothing is stored; a token
/// Oura already considers invalid counts as revoked.
async fn revoke(config: &Config, env: &Env, store: &FileTokenStore) -> Result<bool, CliError> {
    let Some(tokens) = store.load().await? else {
        return Ok(false);
    };
    let app = connect::app(config, env)?;
    match app.revoke(tokens.access_token()).await {
        Ok(()) => Ok(true),
        Err(ouraring::Error::OAuth { error, .. }) if error == INVALID_TOKEN => Ok(true),
        Err(e) => Err(e.into()),
    }
}

fn delete_token_files(path: &Path) -> Result<(), CliError> {
    let mut lock = path.as_os_str().to_owned();
    lock.push(LOCK_SUFFIX);
    for file in [path, Path::new(&lock)] {
        match std::fs::remove_file(file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(CliError::other(format!(
                    "could not delete {} ({e}); delete it yourself to log out",
                    file.display()
                )));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_default_to_all_and_can_be_narrowed() {
        assert_eq!(parse_scopes(&[]).unwrap(), Scope::ALL);
        assert_eq!(
            parse_scopes(&["daily".into(), " heartrate".into()]).unwrap(),
            [Scope::Daily, Scope::Heartrate]
        );
        let err = parse_scopes(&["daily".into(), "dialy".into()]).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(
            err.to_string().contains("known scopes: email, personal"),
            "{err}"
        );
    }

    #[test]
    fn deleting_removes_the_token_file_and_its_lock_and_ignores_missing_ones() {
        let dir = tempfile::tempdir().unwrap();
        let tokens = dir.path().join("tokens.json");
        let lock = dir.path().join("tokens.json.lock");
        std::fs::write(&tokens, "{}").unwrap();
        std::fs::write(&lock, "").unwrap();
        delete_token_files(&tokens).unwrap();
        assert!(!tokens.exists() && !lock.exists());
        delete_token_files(&tokens).unwrap();
    }
}

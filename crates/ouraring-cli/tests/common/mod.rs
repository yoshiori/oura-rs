//! Runs the built `ouraring` binary in an isolated environment.

#![allow(dead_code)]

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Every run must finish within this time, or the test fails.
pub const RUN_TIMEOUT: Duration = Duration::from_secs(30);

pub const CLIENT_ID: &str = "test-client-id";
pub const CLIENT_SECRET: &str = "test-client-secret-value";
pub const STORED_ACCESS: &str = "stored-access-token-value";
pub const STORED_REFRESH: &str = "stored-refresh-token-value";
pub const NEW_ACCESS: &str = "new-access-token-value";
pub const NEW_REFRESH: &str = "new-refresh-token-value";

/// Secrets that must never appear in any output.
pub const SECRETS: [&str; 5] = [
    CLIENT_SECRET,
    STORED_ACCESS,
    STORED_REFRESH,
    NEW_ACCESS,
    NEW_REFRESH,
];

/// A temporary home: `XDG_CONFIG_HOME` and `HOME` point inside it.
pub struct Sandbox {
    _root: tempfile::TempDir,
    pub config_home: PathBuf,
    pub home: PathBuf,
    env: Vec<(String, String)>,
}

impl Sandbox {
    /// A clean environment that points every Oura URL at `mock_uri` and
    /// keeps `login` from opening a browser.
    pub fn new(mock_uri: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        let config_home = root.path().join("config");
        let home = root.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let env = vec![
            ("XDG_CONFIG_HOME", config_home.to_str().unwrap().to_owned()),
            ("HOME", home.to_str().unwrap().to_owned()),
            ("OURARING_NO_BROWSER", "1".to_owned()),
            ("OURARING_API_BASE_URL", mock_uri.to_owned()),
            (
                "OURARING_AUTHORIZE_URL",
                format!("{mock_uri}/oauth/authorize"),
            ),
            ("OURARING_TOKEN_URL", format!("{mock_uri}/oauth/token")),
            ("OURARING_REVOKE_URL", format!("{mock_uri}/oauth/revoke")),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        Self {
            _root: root,
            config_home,
            home,
            env,
        }
    }

    pub fn env(mut self, key: &str, value: &str) -> Self {
        self.env.push((key.to_owned(), value.to_owned()));
        self
    }

    /// Sets the application's credentials through the environment.
    pub fn with_app(self) -> Self {
        self.env("OURA_CLIENT_ID", CLIENT_ID)
            .env("OURA_CLIENT_SECRET", CLIENT_SECRET)
    }

    pub fn config_dir(&self) -> PathBuf {
        self.config_home.join("ouraring")
    }

    pub fn token_file(&self) -> PathBuf {
        self.config_dir().join("tokens.json")
    }

    pub fn lock_file(&self) -> PathBuf {
        self.config_dir().join("tokens.json.lock")
    }

    /// Stores tokens as `ouraring login` would.
    pub fn store_tokens(&self, access: &str, refresh: &str, expires_at: &str) {
        std::fs::create_dir_all(self.config_dir()).unwrap();
        std::fs::write(
            self.token_file(),
            format!(
                r#"{{"access_token":"{access}","refresh_token":"{refresh}","expires_at":"{expires_at}"}}"#
            ),
        )
        .unwrap();
    }

    pub fn store_valid_tokens(&self) {
        self.store_tokens(STORED_ACCESS, STORED_REFRESH, "2099-01-01T00:00:00Z");
    }

    pub fn stored_tokens(&self) -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(self.token_file()).unwrap()).unwrap()
    }

    pub fn spawn(&self, args: &[&str]) -> Running {
        self.spawn_with(args, false)
    }

    /// Spawns with stdout closed right away, as `| head` does after reading.
    pub fn spawn_with_closed_stdout(&self, args: &[&str]) -> Running {
        self.spawn_with(args, true)
    }

    fn spawn_with(&self, args: &[&str], close_stdout: bool) -> Running {
        let mut child = Command::new(env!("CARGO_BIN_EXE_ouraring"))
            .args(args)
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (sender, stderr_lines) = mpsc::channel();
        let stderr_thread = thread::spawn(move || {
            for line in BufReader::new(stderr).lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let stdout_thread = if close_stdout {
            drop(stdout);
            None
        } else {
            Some(thread::spawn(move || {
                let mut text = String::new();
                let mut stdout = stdout;
                stdout.read_to_string(&mut text).unwrap();
                text
            }))
        };
        Running {
            child,
            stdin,
            stderr_lines,
            seen_stderr: Vec::new(),
            stderr_thread: Some(stderr_thread),
            stdout_thread,
            started: Instant::now(),
        }
    }

    pub fn run(&self, args: &[&str]) -> Output {
        self.spawn(args).finish()
    }

    pub fn run_with_stdin(&self, args: &[&str], stdin: &str) -> Output {
        let mut running = self.spawn(args);
        running.write_stdin(stdin);
        running.finish()
    }
}

pub struct Running {
    child: Child,
    stdin: Option<ChildStdin>,
    stderr_lines: Receiver<String>,
    seen_stderr: Vec<String>,
    stderr_thread: Option<JoinHandle<()>>,
    stdout_thread: Option<JoinHandle<String>>,
    started: Instant,
}

impl Running {
    pub fn write_stdin(&mut self, text: &str) {
        let mut stdin = self.stdin.take().expect("stdin was already written");
        stdin.write_all(text.as_bytes()).unwrap();
    }

    /// Waits for a stderr line containing `needle` and returns it.
    pub fn wait_for_stderr(&mut self, needle: &str) -> String {
        loop {
            let left = RUN_TIMEOUT.saturating_sub(self.started.elapsed());
            match self.stderr_lines.recv_timeout(left) {
                Ok(line) => {
                    self.seen_stderr.push(line.clone());
                    if line.contains(needle) {
                        return line;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    let _ = self.child.kill();
                    panic!(
                        "timed out waiting for {needle:?}; stderr: {:?}",
                        self.seen_stderr
                    );
                }
                Err(RecvTimeoutError::Disconnected) => {
                    panic!(
                        "ouraring exited before printing {needle:?}; stderr: {:?}",
                        self.seen_stderr
                    );
                }
            }
        }
    }

    pub fn finish(mut self) -> Output {
        drop(self.stdin.take());
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            if self.started.elapsed() > RUN_TIMEOUT {
                let _ = self.child.kill();
                panic!("ouraring did not finish within {RUN_TIMEOUT:?}");
            }
            thread::sleep(Duration::from_millis(10));
        };
        self.stderr_thread.take().unwrap().join().unwrap();
        let mut stderr = std::mem::take(&mut self.seen_stderr);
        stderr.extend(self.stderr_lines.try_iter());
        let stdout = self
            .stdout_thread
            .take()
            .map(|t| t.join().unwrap())
            .unwrap_or_default();
        let output = Output {
            status,
            stdout,
            stderr: stderr.iter().map(|l| format!("{l}\n")).collect(),
        };
        output.assert_no_secrets(&[]);
        output
    }
}

#[derive(Debug)]
pub struct Output {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    pub fn code(&self) -> Option<i32> {
        self.status.code()
    }

    pub fn assert_success(&self) -> &Self {
        assert_eq!(self.code(), Some(0), "{self:#?}");
        self
    }

    pub fn assert_failure(&self, code: i32, stderr_contains: &str) -> &Self {
        assert_eq!(self.code(), Some(code), "{self:#?}");
        assert!(
            self.stderr.contains(stderr_contains),
            "stderr lacks {stderr_contains:?}: {self:#?}"
        );
        assert!(
            self.stderr.starts_with("ouraring: ") || self.stderr.contains("\nouraring: "),
            "{self:#?}"
        );
        self
    }

    /// Fails if a known secret, or one of `extra`, appears in stdout or stderr.
    pub fn assert_no_secrets(&self, extra: &[&str]) {
        for secret in SECRETS.iter().chain(extra) {
            assert!(
                !self.stdout.contains(secret) && !self.stderr.contains(secret),
                "secret {secret:?} leaked: {self:#?}"
            );
        }
    }
}

pub fn file_mode(path: &Path) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        0o600
    }
}

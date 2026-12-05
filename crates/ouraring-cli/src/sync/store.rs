//! The sync directory on disk: the run lock, atomic file replacement, and
//! reading what is stored.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use jiff::civil::Date;

use crate::error::CliError;

/// Held for the whole run so that two syncs never write the same directory.
pub const LOCK_FILE: &str = ".ouraring-sync.lock";
/// Temporary files are `.<file name>.<pid>.tmp`: hidden, and never matching
/// the `*.jsonl` names that are read as data.
const TEMP_PREFIX: &str = ".";
const TEMP_SUFFIX: &str = ".tmp";
const DATA_SUFFIX: &str = ".jsonl";

/// An output directory locked for this run. The lock is released when this
/// is dropped (or the process ends, however it ends).
#[derive(Debug)]
pub struct OutDir {
    root: PathBuf,
    _lock: File,
}

impl OutDir {
    /// Creates `root` if needed (mode 0700), takes the lock without waiting,
    /// and deletes the temporary files a crashed run left behind in `root`
    /// and in the day-file directories named by `series`.
    pub fn open(root: &Path, series: &[&str]) -> Result<Self, CliError> {
        create_dir(root)?;
        let lock_path = root.join(LOCK_FILE);
        let lock = private_options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|e| io_error("open the lock file", &lock_path, &e))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                return Err(CliError::other(format!(
                    "another `ouraring sync` is writing to {} (it holds {}); let it finish, \
                     or check for a stuck process",
                    root.display(),
                    lock_path.display()
                )));
            }
            Err(TryLockError::Error(e)) => {
                return Err(io_error("lock", &lock_path, &e));
            }
        }
        let out = Self {
            root: root.to_owned(),
            _lock: lock,
        };
        out.remove_temp_files(root)?;
        for name in series {
            let dir = out.series_dir(name);
            if dir.is_dir() {
                out.remove_temp_files(&dir)?;
            }
        }
        Ok(out)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `<root>/<name>.jsonl`.
    pub fn collection_file(&self, name: &str) -> PathBuf {
        self.root.join(format!("{name}{DATA_SUFFIX}"))
    }

    /// `<root>/<name>/`.
    pub fn series_dir(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// `<root>/<name>/<day>.jsonl`.
    pub fn day_file(&self, name: &str, day: Date) -> PathBuf {
        self.series_dir(name).join(format!("{day}{DATA_SUFFIX}"))
    }

    pub fn create_series_dir(&self, name: &str) -> Result<(), CliError> {
        create_dir(&self.series_dir(name))
    }

    fn remove_temp_files(&self, dir: &Path) -> Result<(), CliError> {
        let entries = fs::read_dir(dir).map_err(|e| io_error("read", dir, &e))?;
        for entry in entries {
            let entry = entry.map_err(|e| io_error("read", dir, &e))?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with(TEMP_PREFIX)
                && name.ends_with(TEMP_SUFFIX)
                && entry.file_type().is_ok_and(|t| t.is_file())
            {
                let path = entry.path();
                fs::remove_file(&path)
                    .map_err(|e| io_error("remove the leftover temporary file", &path, &e))?;
            }
        }
        Ok(())
    }
}

/// The UTC days that have a day file in `dir`, or `None` without the
/// directory. Reads only the directory listing, never the files.
pub fn stored_days(dir: &Path) -> Result<Option<Vec<Date>>, CliError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_error("read", dir, &e)),
    };
    let mut days = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| io_error("read", dir, &e))?;
        if let Some(day) = entry.file_name().to_str().and_then(day_of_file_name) {
            days.push(day);
        }
    }
    Ok(Some(days))
}

/// `2026-11-01.jsonl` -> 2026-11-01. Anything else is not a day file.
///
/// jiff also parses `20261101`, `+002026-11-01` and `2026-11-01T00` as dates;
/// of what it accepts, only `YYYY-MM-DD` is 10 characters long.
fn day_of_file_name(name: &str) -> Option<Date> {
    let stem = name.strip_suffix(DATA_SUFFIX)?;
    if stem.len() != 10 {
        return None;
    }
    stem.parse().ok()
}

/// The file's text, or `None` if it does not exist.
pub fn read_text(path: &Path) -> Result<Option<String>, CliError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(io_error("read", path, &e)),
    }
}

/// Replaces `path` with `bytes` so that a reader sees either the old file
/// or the new one, never a part: write a temporary file in the same
/// directory (mode 0600), flush it to disk, rename it over `path`, then
/// flush the directory entry.
pub fn write_atomically(path: &Path, bytes: &[u8]) -> Result<(), CliError> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("data");
    let temp = dir.join(format!(
        "{TEMP_PREFIX}{name}.{}{TEMP_SUFFIX}",
        std::process::id()
    ));
    let result = write_new(&temp, bytes)
        .and_then(|()| fs::rename(&temp, path))
        .and_then(|()| sync_dir(dir));
    if let Err(e) = result {
        let _ = fs::remove_file(&temp);
        return Err(io_error("write", path, &e));
    }
    Ok(())
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = private_options().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

fn private_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options
}

/// Creates `dir` and its missing parents with mode 0700; an existing
/// directory is left as it is.
fn create_dir(dir: &Path) -> Result<(), CliError> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder
        .create(dir)
        .map_err(|e| io_error("create the directory", dir, &e))
}

fn io_error(action: &str, path: &Path, error: &io::Error) -> CliError {
    CliError::other(format!(
        "could not {action} {} ({error}); check that the path is right and writable",
        path.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn only_canonical_day_names_are_day_files() {
        assert_eq!(
            day_of_file_name("2026-11-01.jsonl"),
            Some(date(2026, 11, 1))
        );
        for name in [
            "2026-11-1.jsonl",
            "2026-11-01.json",
            ".2026-11-01.jsonl.123.tmp",
            "2026-13-01.jsonl",
            "x2026-11-01.jsonl",
            "+02026-11-01.jsonl",
            "2026-11-01",
            // Dates jiff parses, in other spellings.
            "20261101.jsonl",
            "+002026-11-01.jsonl",
            "2026-11-01T00.jsonl",
        ] {
            assert_eq!(day_of_file_name(name), None, "{name}");
        }
    }

    #[test]
    fn stored_days_reads_names_only() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(stored_days(&dir.path().join("missing")).unwrap(), None);
        // Unreadable contents do not matter: only the names are looked at.
        fs::write(dir.path().join("2026-11-03.jsonl"), "not json").unwrap();
        fs::write(dir.path().join("2026-11-01.jsonl"), "").unwrap();
        fs::write(dir.path().join(".2026-12-01.jsonl.9.tmp"), "").unwrap();
        fs::write(dir.path().join("notes.txt"), "").unwrap();
        let mut days = stored_days(dir.path()).unwrap().unwrap();
        days.sort();
        assert_eq!(days, [date(2026, 11, 1), date(2026, 11, 3)]);
    }

    #[test]
    fn atomic_writes_replace_the_file_and_leave_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jsonl");
        write_atomically(&path, b"one\n").unwrap();
        // A reader that opened the old file keeps reading the old file: the
        // new one is renamed over it, not written into it.
        let mut reader = File::open(&path).unwrap();
        write_atomically(&path, b"two\n").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two\n");
        let mut old = String::new();
        io::Read::read_to_string(&mut reader, &mut old).unwrap();
        assert_eq!(old, "one\n");
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["a.jsonl"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn a_second_open_fails_fast_while_the_first_holds_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("out");
        let first = OutDir::open(&root, &[]).unwrap();
        let error = OutDir::open(&root, &[]).unwrap_err();
        assert!(
            error.to_string().contains("another `ouraring sync`"),
            "{error}"
        );
        drop(first);
        OutDir::open(&root, &[]).unwrap();
    }

    #[test]
    fn open_removes_leftover_temporary_files_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("heartrate")).unwrap();
        for name in [
            ".daily_sleep.jsonl.42.tmp",
            "heartrate/.2026-11-01.jsonl.42.tmp",
            "daily_sleep.jsonl",
            "keep.tmp",
            ".hidden",
        ] {
            fs::write(root.join(name), "x").unwrap();
        }
        let _out = OutDir::open(root, &["heartrate"]).unwrap();
        assert!(!root.join(".daily_sleep.jsonl.42.tmp").exists());
        assert!(!root.join("heartrate/.2026-11-01.jsonl.42.tmp").exists());
        for kept in ["daily_sleep.jsonl", "keep.tmp", ".hidden", LOCK_FILE] {
            assert!(root.join(kept).exists(), "{kept}");
        }
    }
}

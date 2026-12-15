//! The desktop log file, rolled over by size (issue #384).
//!
//! `elementium.log` is the file being written. When the next line would take it past
//! [`LogLimits::max_bytes`] it becomes `elementium.log.1`, older files move up one number, and
//! files numbered past [`LogLimits::kept`] are removed. Every file stays owner-only.
//!
//! A log already over the limit when the app starts was written before rotation existed. It
//! is renamed to `elementium.log.unrotated` (or `.unrotated.1`, …) and never removed, so
//! whoever owns it decides what to do with it.

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

/// How big the log grows before it rolls over, and how many old files are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogLimits {
    /// The size a file may reach before the next line starts a new one. A single line
    /// longer than this is still written whole.
    pub max_bytes: u64,
    /// Old files kept beside the current one; the oldest beyond this are removed.
    pub kept: usize,
}

impl Default for LogLimits {
    /// 50 MiB a file, four old files: at most 250 MiB of log.
    fn default() -> Self {
        Self {
            max_bytes: 50 << 20,
            kept: 4,
        }
    }
}

/// Why the log could not be opened or rolled over.
#[derive(Debug, thiserror::Error)]
pub enum LogFileError {
    #[error("could not create the log directory {}", path.display())]
    CreateDir { path: PathBuf, source: io::Error },
    #[error("could not open the log file {}", path.display())]
    Open { path: PathBuf, source: io::Error },
    #[error("could not restrict the log file {} to its owner", path.display())]
    Restrict { path: PathBuf, source: io::Error },
    #[error("could not read the size of the log file {}", path.display())]
    Size { path: PathBuf, source: io::Error },
    #[error("could not set the oversized log {} aside as {}", from.display(), to.display())]
    SetAside {
        from: PathBuf,
        to: PathBuf,
        source: io::Error,
    },
    #[error("could not remove the old log file {}", path.display())]
    Prune { path: PathBuf, source: io::Error },
    #[error("could not move the log file {} to {}", from.display(), to.display())]
    Rotate {
        from: PathBuf,
        to: PathBuf,
        source: io::Error,
    },
}

/// A [`Write`] that appends to the log and rolls it over at its size limit.
///
/// Each `write` call is taken as whole: the rollover happens before a write, never inside
/// one, so a line written in one call never spans two files.
#[derive(Debug)]
pub struct RotatingLog {
    path: PathBuf,
    limits: LogLimits,
    file: File,
    written: u64,
}

impl RotatingLog {
    /// Open the log for appending, creating its directory, and set aside a log already over
    /// the limit (see the module docs).
    ///
    /// # Errors
    /// Returns an error naming the step and path that failed.
    pub fn open(path: &Path, limits: LogLimits) -> Result<Self, LogFileError> {
        let span =
            tracing::info_span!("log.open", max_bytes = limits.max_bytes, kept = limits.kept);
        let _entered = span.enter();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|source| LogFileError::CreateDir {
                path: dir.to_path_buf(),
                source,
            })?;
        }
        let existing = match std::fs::metadata(path) {
            Ok(meta) => meta.len(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => 0,
            Err(source) => {
                return Err(LogFileError::Size {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        if existing > limits.max_bytes {
            let aside = set_aside(path)?;
            tracing::warn!(
                bytes = existing,
                aside = %aside.display(),
                "the log was over its size limit from before rotation; set aside, not removed"
            );
        }
        let file = open_private(path)?;
        let written = file
            .metadata()
            .map_err(|source| LogFileError::Size {
                path: path.to_path_buf(),
                source,
            })?
            .len();
        Ok(Self {
            path: path.to_path_buf(),
            limits,
            file,
            written,
        })
    }

    /// Move the current file to `.1`, shift the older ones up, drop those past the limit, and
    /// start a fresh file.
    fn roll_over(&mut self) -> Result<(), LogFileError> {
        let span = tracing::info_span!("log.rotate", kept = self.limits.kept);
        let _entered = span.enter();
        // Best effort: the bytes are already in the kernel's hands once written.
        drop(self.file.flush());
        let oldest = numbered(&self.path, self.limits.kept.max(1));
        match std::fs::remove_file(&oldest) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(LogFileError::Prune {
                    path: oldest,
                    source,
                });
            }
        }
        for n in (1..self.limits.kept).rev() {
            rename_if_present(
                &numbered(&self.path, n),
                &numbered(&self.path, n.saturating_add(1)),
            )?;
        }
        if self.limits.kept == 0 {
            std::fs::remove_file(&self.path).map_err(|source| LogFileError::Prune {
                path: self.path.clone(),
                source,
            })?;
        } else {
            rename_if_present(&self.path, &numbered(&self.path, 1))?;
        }
        self.file = open_private(&self.path)?;
        self.written = 0;
        Ok(())
    }
}

impl Write for RotatingLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let len = u64::try_from(buf.len()).unwrap_or(u64::MAX);
        if self.written > 0
            && self.written.saturating_add(len) > self.limits.max_bytes
            && let Err(error) = self.roll_over()
        {
            // Keep logging to the current file rather than losing lines; try again once
            // another full file's worth has been written.
            // This runs on the non-blocking appender's worker. The event goes back through its
            // channel, which is lossy (the default), so the worker never waits on itself.
            tracing::warn!(%error, "log rotation failed; still writing to the current file");
            self.written = 0;
        }
        self.file.write_all(buf)?;
        self.written = self.written.saturating_add(len);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// `path` with `.n` appended: `elementium.log.2`.
fn numbered(path: &Path, n: usize) -> PathBuf {
    with_suffix(path, &format!(".{n}"))
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn rename_if_present(from: &Path, to: &Path) -> Result<(), LogFileError> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(LogFileError::Rotate {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            source,
        }),
    }
}

/// Rename an oversized log to the first free `.unrotated` name, outside the numbered set so
/// rotation never removes it.
fn set_aside(path: &Path) -> Result<PathBuf, LogFileError> {
    let mut aside = with_suffix(path, ".unrotated");
    let mut n = 0_usize;
    while aside.exists() {
        n = n.saturating_add(1);
        aside = with_suffix(path, &format!(".unrotated.{n}"));
    }
    std::fs::rename(path, &aside).map_err(|source| LogFileError::SetAside {
        from: path.to_path_buf(),
        to: aside.clone(),
        source,
    })?;
    Ok(aside)
}

/// Open the log for appending, owner-only. The log holds call and account diagnostics, so
/// a file left readable by others by an earlier version or a loose umask is tightened too.
fn open_private(path: &Path) -> Result<File, LogFileError> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    options.mode(0o600);
    let file = options.open(path).map_err(|source| LogFileError::Open {
        path: path.to_path_buf(),
        source,
    })?;
    #[cfg(unix)]
    file.set_permissions(std::fs::Permissions::from_mode(0o600))
        .map_err(|source| LogFileError::Restrict {
            path: path.to_path_buf(),
            source,
        })?;
    Ok(file)
}

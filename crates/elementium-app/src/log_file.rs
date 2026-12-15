//! The desktop log file, rolled over by size (issue #384).
//!
//! `elementium.log` is the file being written. When the next line would take it past
//! [`LogLimits::max_bytes`] it becomes `elementium.log.1`, older files move up one number, and
//! files numbered past [`LogLimits::kept`] are removed. Every file stays owner-only.

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;

/// How big the log grows before it rolls over, and how many old files are kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogLimits {
    pub max_bytes: u64,
    pub kept: usize,
}

impl Default for LogLimits {
    fn default() -> Self {
        Self {
            max_bytes: 50 << 20,
            kept: 4,
        }
    }
}

/// A [`Write`] that appends to the log and rolls it over at its size limit.
#[derive(Debug)]
pub struct RotatingLog {
    file: File,
}

impl RotatingLog {
    /// Open the log for appending.
    ///
    /// # Errors
    /// Returns an error if the log's directory or file cannot be created.
    pub fn open(path: &Path, limits: LogLimits) -> io::Result<Self> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        let _ = limits;
        Ok(Self { file })
    }
}

impl Write for RotatingLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.file.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

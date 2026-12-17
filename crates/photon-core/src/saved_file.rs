//! Saving a message's file to a folder, and what to tell the user about it.
//!
//! The GUI fetches the bytes and shows the lines; the rules live here: a file never replaces
//! another, it is created without the permission to run it, and only kinds of file that cannot
//! run code are opened afterwards. Lines carry the file's name and the cause of a failure,
//! never its contents.

use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use crate::download_name::{may_open, variant};

/// How many "name (n).ext" variants are tried before giving up on a free name.
const MAX_VARIANTS: u32 = 999;

/// Opens one saved file with the desktop's default app.
pub type OpenFile = dyn Fn(&Path) -> io::Result<()> + Send + Sync;

/// Write `bytes` into `dir` under `name`, or the first free variant of it. Never replaces a
/// file, and creates the file without the permission to run it.
///
/// # Errors
/// The folder cannot be made or written, or every variant up to "(999)" is taken.
pub fn write_new(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    for n in 0..=MAX_VARIANTS {
        let path = dir.join(variant(name, n));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o644);
        }
        match options.open(&path) {
            Ok(mut file) => {
                file.write_all(bytes)?;
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("no free name for {name}"),
    ))
}

/// The line shown while `name` is being fetched and written.
#[must_use]
pub fn saving_line(name: &str) -> String {
    format!("Saving {name}…")
}

/// The line shown when the file could not be downloaded.
#[must_use]
pub fn download_failed_line(name: &str, error: &dyn std::fmt::Display) -> String {
    format!("Couldn't download {name}: {error}")
}

/// The line shown when the file could not be written.
#[must_use]
pub fn save_failed_line(name: &str, error: &dyn std::fmt::Display) -> String {
    format!("Couldn't save {name}: {error}")
}

/// What happened once `path` was written for a file asked for as `requested`: opens it with
/// `opener` when `open` is set and its kind is safe, and returns the line to show.
#[must_use]
pub fn saved_line(
    requested: &str,
    path: &Path,
    open: bool,
    opener: &dyn Fn(&Path) -> io::Result<()>,
) -> String {
    let saved = path.file_name().map_or_else(
        || requested.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    if !open {
        return format!("Saved {saved} to Downloads.");
    }
    if !may_open(&saved) {
        return format!("Saved {saved} to Downloads. Photon doesn't open this kind of file.");
    }
    match opener(path) {
        Ok(()) => format!("Opened {saved}."),
        Err(error) => {
            tracing::warn!(%error, "saved file not opened");
            format!("Saved {saved} to Downloads, but couldn't open it: {error}")
        }
    }
}

//! Saving a message's file to a folder, and what to tell the user about it.
//!
//! The GUI fetches the bytes and shows the lines; the rules live here: a file never replaces
//! another, it is created without the permission to run it, and only kinds of file that cannot
//! run code are opened afterwards. Lines carry the file's name and the cause of a failure,
//! never its contents.

use photon_text::tr;
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use crate::download_name::{may_open, safe_name, variant};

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
    write_as(dir, name, bytes, 0o644)
}

/// [`write_new`], for a file only this computer's user may read.
///
/// # Errors
/// As [`write_new`].
pub fn write_private(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    write_as(dir, name, bytes, 0o600)
}

/// An empty file in `dir` under `name`, or the first free variant of it, open to write, and
/// where it is. Only this computer's user may read it.
///
/// # Errors
/// As [`write_new`].
pub fn create_private(dir: &Path, name: &str) -> io::Result<(File, PathBuf)> {
    create_as(dir, name, 0o600)
}

/// [`create_private`], for a file as others are.
///
/// # Errors
/// As [`write_new`].
pub fn create_new(dir: &Path, name: &str) -> io::Result<(File, PathBuf)> {
    create_as(dir, name, 0o644)
}

/// [`write_new`], for a file somebody else sent. See [`mark_from_others`].
///
/// # Errors
/// As [`write_new`].
pub fn write_received(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    let path = write_new(dir, name, bytes)?;
    mark_from_others(&path);
    Ok(path)
}

/// Tell the system that the file at `path` came from somebody else.
///
/// Windows and its apps treat such a file with more care, as they do one a browser saved. Other
/// systems have no such mark. A disk that cannot keep it still keeps the file.
#[cfg_attr(not(windows), allow(clippy::missing_const_for_fn, unused_variables))]
pub fn mark_from_others(path: &Path) {
    #[cfg(windows)]
    {
        let mut mark = path.as_os_str().to_owned();
        mark.push(":Zone.Identifier");
        // Three is the internet.
        if let Err(error) = std::fs::write(&mark, "[ZoneTransfer]\r\nZoneId=3\r\n") {
            tracing::warn!(%error, "a saved file is not marked as one from somebody else");
        }
    }
}

fn write_as(dir: &Path, name: &str, bytes: &[u8], mode: u32) -> io::Result<PathBuf> {
    let (mut file, path) = create_as(dir, name, mode)?;
    file.write_all(bytes)?;
    Ok(path)
}

/// Unix takes `mode` for the new file; other systems have no such thing.
#[cfg_attr(not(unix), allow(unused_variables))]
fn create_as(dir: &Path, name: &str, mode: u32) -> io::Result<(File, PathBuf)> {
    std::fs::create_dir_all(dir)?;
    for n in 0..=MAX_VARIANTS {
        let path = dir.join(variant(name, n));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(mode);
        }
        match options.open(&path) {
            Ok(file) => return Ok((file, path)),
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
    tr!("Saving {name}…", name = name)
}

/// The line shown when the file could not be downloaded.
#[must_use]
pub fn download_failed_line(name: &str, error: &dyn std::fmt::Display) -> String {
    tr!("Couldn't download {name}: {cause}", name = name, cause = error)
}

/// The line shown when the file could not be written.
#[must_use]
pub fn save_failed_line(name: &str, error: &dyn std::fmt::Display) -> String {
    tr!("Couldn't save {name}: {cause}", name = name, cause = error)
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
        return tr!("Saved {name} to Downloads.", name = saved);
    }
    if !may_open(&saved) {
        return tr!("Saved {saved} to Downloads. Photon doesn't open this kind of file.", saved = saved);
    }
    match opener(path) {
        Ok(()) => tr!("Opened {name}.", name = saved),
        Err(error) => {
            tracing::warn!(%error, "saved file not opened");
            tr!(
                "Saved {saved} to Downloads, but couldn't open it: {cause}",
                saved = saved,
                cause = error
            )
        }
    }
}

/// The end of one save: the line to show, and whether it reads as a problem.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub text: String,
    pub failed: bool,
}

/// Finish saving a file asked for as `requested`, once its bytes were fetched.
///
/// `fetched` holds why they were not, when they were not. The name is cleaned first so it
/// cannot leave `dir`; nothing is written when the download failed.
#[must_use]
#[tracing::instrument(name = "saved_file.finish", skip_all, fields(fetched = fetched.is_ok(), open))]
pub fn finish<E: std::fmt::Display>(
    dir: &Path,
    requested: &str,
    fetched: Result<Vec<u8>, E>,
    open: bool,
    opener: &dyn Fn(&Path) -> io::Result<()>,
) -> Finished {
    let name = safe_name(requested);
    let bytes = match fetched {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(%error, "file not fetched");
            return Finished {
                text: download_failed_line(&name, &error),
                failed: true,
            };
        }
    };
    match write_received(dir, &name, &bytes) {
        Ok(path) => Finished {
            text: saved_line(&name, &path, open, opener),
            failed: false,
        },
        Err(error) => {
            tracing::warn!(%error, "file not saved");
            Finished {
                text: save_failed_line(&name, &error),
                failed: true,
            }
        }
    }
}

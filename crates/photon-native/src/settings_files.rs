//! Settings files: saved to the Downloads folder, and asked for with the desktop's chooser.
//!
//! Each runs on a thread of its own, which ends with the answer.

use std::fs::File;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use photon_core::download_name::variant;
use photon_core::settings::sections::backup::{OnRead, OnSaved, SettingsFileError, SettingsFiles};
use photon_core::settings::transfer::MAX_BYTES;
use photon_text::tr;

use crate::files::FileKinds;

/// Names tried before giving up on a folder full of them.
const MOST_NAMES: u32 = 1000;

/// The user's Downloads folder and the desktop's file chooser.
#[derive(Debug, Clone, Copy, Default)]
pub struct DesktopSettingsFiles;

impl SettingsFiles for DesktopSettingsFiles {
    fn save(&self, name: &'static str, bytes: Vec<u8>, saved: OnSaved) {
        on_a_thread(move || {
            let written = crate::files::downloads_dir()
                .ok_or_else(|| std::io::Error::from(ErrorKind::NotFound))
                .and_then(|dir| write_new(&dir, name, &bytes));
            saved(written.map_err(|error| {
                tracing::warn!(%error, "settings file not saved");
                SettingsFileError::NotSaved
            }));
        });
    }

    fn choose(&self, read: OnRead) {
        on_a_thread(move || {
            read(ask().and_then(|file| file.map(|file| contents(&file)).transpose()));
        });
    }
}

fn on_a_thread(work: impl FnOnce() + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("settings-file".to_owned())
        .spawn(work);
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start the settings file thread");
    }
}

/// Writes `bytes` in `dir` under the first name like `name` that no file has.
fn write_new(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    for n in 0..MOST_NAMES {
        let path = dir.join(variant(name, n));
        match File::create_new(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(bytes) {
                    // Only the file made just above goes; it holds half the settings.
                    let _ = std::fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

fn ask() -> Result<Option<PathBuf>, SettingsFileError> {
    let kinds = FileKinds {
        name: tr!("Settings files"),
        mime_types: &["application/json"],
        extensions: &["json"],
    };
    let file = crate::files::ask_for_file(tr!("Choose a settings file"), "Choose", Some(kinds));
    futures_lite::future::block_on(file).map_err(|error| {
        tracing::warn!(%error, "could not ask for a settings file");
        SettingsFileError::NoChooser
    })
}

/// What `file` holds, never reading past what a settings file can be.
fn contents(file: &Path) -> Result<Vec<u8>, SettingsFileError> {
    let unreadable = |error: std::io::Error| {
        tracing::warn!(%error, "chosen settings file not read");
        SettingsFileError::Unreadable
    };
    let mut bytes = Vec::new();
    let most = u64::try_from(MAX_BYTES).unwrap_or(u64::MAX);
    File::open(file)
        .and_then(|file| file.take(most.saturating_add(1)).read_to_end(&mut bytes))
        .map_err(unreadable)?;
    if bytes.len() > MAX_BYTES {
        return Err(unreadable(ErrorKind::FileTooLarge.into()));
    }
    Ok(bytes)
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail loudly")]
mod tests {
    use super::*;

    #[test]
    fn a_file_already_there_is_never_written_over() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let first = write_new(dir.path(), "a.json", b"one").expect("written");
        let second = write_new(dir.path(), "a.json", b"two").expect("written");
        assert_eq!(first, dir.path().join("a.json"));
        assert_eq!(second, dir.path().join("a (1).json"));
        assert_eq!(contents(&first), Ok(b"one".to_vec()));
        assert_eq!(contents(&second), Ok(b"two".to_vec()));
    }

    #[test]
    fn a_file_too_big_or_gone_is_not_read() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let big = write_new(dir.path(), "a.json", &vec![b' '; MAX_BYTES + 1]).expect("written");
        assert_eq!(contents(&big), Err(SettingsFileError::Unreadable));
        let gone = dir.path().join("gone.json");
        assert_eq!(contents(&gone), Err(SettingsFileError::Unreadable));
    }
}

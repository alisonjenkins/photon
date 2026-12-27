//! Settings carried to another computer in one file.
//!
//! Only the settings listed in [`moved`] travel: choices that mean the same on every computer.
//! Devices, file paths, stream ports and anything about other people stay where they are. A
//! file is checked whole before any of it is used, and used at the next start, before the
//! first setting is read: every page then starts from it as it does from its own files.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::sections;
use super::store::{Setting, SettingsStorage, parse, setting_path};

/// The form of the file. A file with a higher number is from a Photon newer than this one.
const VERSION: u32 = 1;

/// Files past this are no settings Photon wrote.
pub const MAX_BYTES: usize = 256 * 1024;

/// A setting that travels.
pub(crate) struct Moved {
    key: &'static str,
    path: fn(&Path) -> PathBuf,
    /// The setting in these bytes, brought into range and without what stays behind.
    /// `None` when the bytes are not this setting.
    clean: fn(&[u8]) -> Option<Value>,
}

impl Moved {
    /// `T` as it is.
    pub(crate) const fn whole<T: Setting>() -> Self {
        Self::cleaned::<T>(|bytes| serde_json::to_value(parse::<T>(bytes).ok()?).ok())
    }

    /// `T` as `clean` leaves it.
    pub(crate) const fn cleaned<T: Setting>(clean: fn(&[u8]) -> Option<Value>) -> Self {
        Self {
            key: T::KEY,
            path: setting_path::<T>,
            clean,
        }
    }
}

/// Every setting that travels.
fn moved() -> impl Iterator<Item = Moved> {
    sections::calls::moved().into_iter().chain([
        Moved::whole::<sections::appearance::AppearancePrefs>(),
        Moved::whole::<sections::language::LanguagePrefs>(),
        Moved::whole::<sections::notifications::NotificationPrefs>(),
        Moved::whole::<sections::privacy::PrivacyPrefs>(),
        Moved::whole::<sections::sounds::SoundPrefs>(),
        Moved::whole::<sections::streamer::StreamerPrefs>(),
        Moved::whole::<sections::time::TimePrefs>(),
        crate::room_filter::moved(),
        crate::spelling::moved(),
        crate::text_shortcuts::moved(),
        crate::translations::moved(),
        sections::voice::moved(),
    ])
}

#[derive(Serialize, Deserialize)]
struct SettingsFile {
    photon_settings: u32,
    settings: Map<String, Value>,
}

/// Why a file can't be used as settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TransferError {
    /// Not something [`gather`] wrote, or damaged since.
    #[error("This is not a Photon settings file. Nothing was changed.")]
    NotSettings,
    /// Written by a newer Photon.
    #[error("This file is from a newer version of Photon. Update Photon first.")]
    Newer,
    /// The settings folder can't be read or written.
    #[error("The settings could not be read or saved on this computer.")]
    Storage,
}

/// The file that waits in `dir` for the next start.
fn waiting(dir: &Path) -> PathBuf {
    dir.join("imported-settings.json")
}

/// The settings kept in `dir` that travel, as one file. One never changed, or damaged, is
/// there as Photon starts out with it, so the file stands for all of them.
///
/// # Errors
/// [`TransferError::Storage`] when a setting's file is there and can't be read.
pub fn gather(storage: &dyn SettingsStorage, dir: &Path) -> Result<Vec<u8>, TransferError> {
    let mut settings = Map::new();
    for moved in moved() {
        let kept = storage
            .read(&(moved.path)(dir))
            .map_err(|error| failed("read", &error))?;
        let value = kept
            .and_then(|bytes| (moved.clean)(&bytes))
            .or_else(|| (moved.clean)(b"{}"));
        if let Some(value) = value {
            settings.insert(moved.key.to_owned(), value);
        }
    }
    let file = SettingsFile {
        photon_settings: VERSION,
        settings,
    };
    serde_json::to_vec_pretty(&file).map_err(|_| TransferError::Storage)
}

/// Checks `bytes` and leaves them in `dir` for [`take_waiting`].
///
/// # Errors
/// [`TransferError`]; nothing is kept then.
pub fn keep_for_next_start(
    storage: &dyn SettingsStorage,
    dir: &Path,
    bytes: &[u8],
) -> Result<(), TransferError> {
    if read_file(bytes)?.is_empty() {
        return Err(TransferError::NotSettings);
    }
    storage
        .write(&waiting(dir), bytes)
        .map_err(|error| failed("write", &error))
}

/// Puts the settings waiting in `dir`, if any, in place of those kept there. Called before any
/// setting is read.
pub(super) fn take_waiting(storage: &dyn SettingsStorage, dir: &Path) {
    let bytes = match storage.read(&waiting(dir)) {
        // Taken before: a storage only replaces files, it does not delete them.
        Ok(Some(bytes)) if !bytes.is_empty() => bytes,
        Ok(_) => return,
        Err(error) => {
            tracing::warn!(%error, "settings from a file could not be read");
            return;
        }
    };
    match read_file(&bytes) {
        Ok(settings) => {
            let mut taken = 0_usize;
            for (path, value) in settings {
                match storage.write(&path(dir), &value) {
                    Ok(()) => taken = taken.saturating_add(1),
                    Err(error) => tracing::warn!(%error, "a setting from a file was not kept"),
                }
            }
            tracing::info!(settings = taken, "settings taken from a file");
        }
        Err(error) => tracing::warn!(%error, "settings from a file not used"),
    }
    // Also after a failure, or every start would try again over newer choices.
    if let Err(error) = storage.write(&waiting(dir), &[]) {
        tracing::warn!(%error, "settings from a file could not be cleared");
    }
}

type PathIn = fn(&Path) -> PathBuf;

/// The settings in `bytes` that this Photon knows, each with where it is kept.
fn read_file(bytes: &[u8]) -> Result<Vec<(PathIn, Vec<u8>)>, TransferError> {
    if bytes.len() > MAX_BYTES {
        return Err(TransferError::NotSettings);
    }
    let file: SettingsFile =
        serde_json::from_slice(bytes).map_err(|_| TransferError::NotSettings)?;
    if file.photon_settings > VERSION {
        return Err(TransferError::Newer);
    }
    moved()
        .filter_map(|moved| Some((file.settings.get(moved.key)?, moved)))
        .map(|(value, moved)| {
            let clean = serde_json::to_vec(value)
                .ok()
                .and_then(|bytes| (moved.clean)(&bytes))
                .and_then(|value| serde_json::to_vec_pretty(&value).ok())
                .ok_or(TransferError::NotSettings)?;
            Ok((moved.path, clean))
        })
        .collect()
}

fn failed(what: &str, error: &std::io::Error) -> TransferError {
    tracing::warn!(what, %error, "the settings folder failed");
    TransferError::Storage
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail loudly")]
mod tests {
    use super::*;
    use crate::settings::MemoryStorage;

    const DIR: &str = "/data";

    fn write(storage: &MemoryStorage, name: &str, text: &str) {
        storage
            .write(&Path::new(DIR).join(name), text.as_bytes())
            .expect("written");
    }

    fn text(storage: &MemoryStorage, name: &str) -> String {
        let bytes = storage.read(&Path::new(DIR).join(name)).expect("read");
        String::from_utf8(bytes.unwrap_or_default()).expect("text")
    }

    #[test]
    fn choices_travel_and_devices_people_and_paths_stay() {
        let old = MemoryStorage::default();
        write(&old, "settings-appearance.json", r#"{"compact": true}"#);
        write(&old, "settings-keep_awake.json", r#"{"in_calls": false}"#);
        write(
            &old,
            "settings-voice.json",
            r#"{"push_to_talk": true, "ignore_upstream_on": ["Desk mic"]}"#,
        );
        write(&old, "settings-spelling.json", r#"{"words": ["photon"]}"#);
        write(
            &old,
            "settings-call_volumes.json",
            r#"{"people": {"@a:b.c": 50}}"#,
        );
        write(
            &old,
            "settings-call_devices.json",
            r#"{"microphone": "usb-1234"}"#,
        );
        write(
            &old,
            "settings-own-sounds.json",
            r#"{"ring": "/home/a/ring.ogg"}"#,
        );
        let file = gather(&old, Path::new(DIR)).expect("gathered");
        let shown = String::from_utf8(file.clone()).expect("text");
        for stays in ["@a:b.c", "usb-1234", "Desk mic", "/home/a"] {
            assert!(!shown.contains(stays), "{stays} in {shown}");
        }

        let new = MemoryStorage::default();
        write(&new, "settings-appearance.json", r#"{"compact": false}"#);
        keep_for_next_start(&new, Path::new(DIR), &file).expect("kept");
        assert!(text(&new, "settings-appearance.json").contains("false"));
        take_waiting(&new, Path::new(DIR));
        assert!(text(&new, "settings-appearance.json").contains(r#""compact": true"#));
        assert!(text(&new, "settings-keep_awake.json").contains("false"));
        assert!(text(&new, "settings-spelling.json").contains("photon"));
        assert!(text(&new, "settings-voice.json").contains(r#""push_to_talk": true"#));
    }

    #[test]
    fn choices_never_made_travel_as_the_usual_ones() {
        let file = gather(&MemoryStorage::default(), Path::new(DIR)).expect("gathered");
        let new = MemoryStorage::default();
        write(&new, "settings-appearance.json", r#"{"compact": true}"#);
        keep_for_next_start(&new, Path::new(DIR), &file).expect("kept");
        take_waiting(&new, Path::new(DIR));
        assert!(text(&new, "settings-appearance.json").contains(r#""compact": false"#));
        assert_eq!(read_file(&file).map(|all| all.len()), Ok(moved().count()));
    }

    #[test]
    fn a_file_is_taken_once() {
        let storage = MemoryStorage::default();
        write(&storage, "settings-appearance.json", r#"{"compact": true}"#);
        let file = gather(&storage, Path::new(DIR)).expect("gathered");
        keep_for_next_start(&storage, Path::new(DIR), &file).expect("kept");
        take_waiting(&storage, Path::new(DIR));
        write(
            &storage,
            "settings-appearance.json",
            r#"{"compact": false}"#,
        );
        take_waiting(&storage, Path::new(DIR));
        assert!(text(&storage, "settings-appearance.json").contains("false"));
    }

    #[test]
    fn a_file_photon_did_not_write_is_refused_whole() {
        let storage = MemoryStorage::default();
        let try_out = |text: &str| keep_for_next_start(&storage, Path::new(DIR), text.as_bytes());
        for text in [
            "",
            "not json",
            "{}",
            r#"{"photon_settings": 1, "settings": {}}"#,
            r#"{"photon_settings": 1, "settings": {"unheard_of": {}}}"#,
            r#"{"photon_settings": 1, "settings": {"time": {}, "appearance": 3}}"#,
        ] {
            assert_eq!(try_out(text), Err(TransferError::NotSettings), "{text}");
        }
        assert_eq!(
            try_out(r#"{"photon_settings": 2, "settings": {"time": {}}}"#),
            Err(TransferError::Newer)
        );
        let long = " ".repeat(MAX_BYTES + 1);
        assert_eq!(try_out(&long), Err(TransferError::NotSettings));
        assert_eq!(text(&storage, "imported-settings.json"), "");
    }

    #[test]
    fn a_setting_a_later_photon_added_is_passed_over() {
        let storage = MemoryStorage::default();
        let file = r#"{"photon_settings": 1, "settings": {"time": {}, "unheard_of": {}}}"#;
        assert_eq!(
            keep_for_next_start(&storage, Path::new(DIR), file.as_bytes()),
            Ok(())
        );
    }

    #[test]
    fn each_setting_is_listed_once() {
        let mut keys: Vec<_> = moved().map(|moved| moved.key).collect();
        let all = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), all);
    }
}

//! Keeping each setting in its own small JSON file beside the session metadata.
//!
//! One file per setting, named by its [`Setting::KEY`], so features never share a file and a
//! setting that cannot be read falls back to its defaults alone. Where the bytes go is a
//! [`SettingsStorage`]: a folder on disk, the browser's `localStorage`, or memory in tests.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Something the user chose that is kept between launches.
///
/// Derive `Serialize` and `Deserialize` with `#[serde(default)]`, so a file written before a
/// field existed still reads, keeping its other choices.
pub trait Setting:
    Clone + PartialEq + std::fmt::Debug + Serialize + DeserializeOwned + Default + Send + Sync + 'static
{
    /// The setting's name in its file's name: lower case, `_` between words, and never
    /// changed once released, or the saved choice is lost.
    const KEY: &'static str;

    /// The value with anything out of range brought back in, as read from a file someone may
    /// have edited. The default keeps it as it is.
    #[must_use]
    fn sanitised(self) -> Self {
        self
    }
}

/// Where setting files are read and written, by path.
pub trait SettingsStorage: Send + Sync {
    /// The bytes at `path`, or `None` when nothing was ever written there.
    ///
    /// # Errors
    /// The read error when the bytes exist but cannot be read.
    fn read(&self, path: &Path) -> std::io::Result<Option<Vec<u8>>>;

    /// Replaces the bytes at `path` in one step, so a crash never leaves half a file.
    ///
    /// # Errors
    /// The write error when the bytes cannot be stored.
    fn write(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()>;
}

/// Files on disk. Not for the browser, where there is no file system: that build brings its
/// own [`SettingsStorage`].
#[derive(Debug, Default, Clone, Copy)]
pub struct FsStorage;

impl SettingsStorage for FsStorage {
    fn read(&self, path: &Path) -> std::io::Result<Option<Vec<u8>>> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        crate::private_file::replace(path, bytes)
    }
}

/// Where the target keeps the session's metadata: files on disk, and in the browser
/// `localStorage` keys of the same names.
#[derive(Debug, Default, Clone, Copy)]
pub struct PlatformStorage;

impl SettingsStorage for PlatformStorage {
    fn read(&self, path: &Path) -> std::io::Result<Option<Vec<u8>>> {
        crate::runtime::read_session_meta(path)
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        crate::runtime::write_session_meta(path, bytes)
    }
}

/// Files kept in memory, for tests and for a core with no data directory.
#[derive(Debug, Default)]
pub struct MemoryStorage {
    files: Mutex<HashMap<PathBuf, Vec<u8>>>,
}

impl SettingsStorage for MemoryStorage {
    fn read(&self, path: &Path) -> std::io::Result<Option<Vec<u8>>> {
        let files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(files.get(path).cloned())
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        self.files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.to_path_buf(), bytes.to_vec());
        Ok(())
    }
}

/// Why a setting could not be read or kept.
#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("could not read the {key} settings")]
    Read {
        key: &'static str,
        #[source]
        source: std::io::Error,
    },
    #[error("the {key} settings are not valid")]
    Parse {
        key: &'static str,
        #[source]
        source: serde_json::Error,
    },
    #[error("could not encode the {key} settings")]
    Encode {
        key: &'static str,
        #[source]
        source: serde_json::Error,
    },
    #[error("could not save the {key} settings")]
    Write {
        key: &'static str,
        #[source]
        source: std::io::Error,
    },
}

/// The file `T` is kept in, inside `dir`.
#[must_use]
pub fn setting_path<T: Setting>(dir: &Path) -> PathBuf {
    dir.join(format!("settings-{}.json", T::KEY))
}

/// `T` as written in `bytes`, brought into range.
///
/// # Errors
/// [`SettingsError::Parse`] when the bytes are not a `T`.
pub fn parse<T: Setting>(bytes: &[u8]) -> Result<T, SettingsError> {
    serde_json::from_slice::<T>(bytes)
        .map(Setting::sanitised)
        .map_err(|source| SettingsError::Parse {
            key: T::KEY,
            source,
        })
}

/// `T` read from `dir`, or `None` when it was never saved.
///
/// # Errors
/// [`SettingsError::Read`] or [`SettingsError::Parse`].
pub fn read<T: Setting>(
    storage: &dyn SettingsStorage,
    dir: &Path,
) -> Result<Option<T>, SettingsError> {
    let bytes = storage
        .read(&setting_path::<T>(dir))
        .map_err(|source| SettingsError::Read {
            key: T::KEY,
            source,
        })?;
    bytes.map(|bytes| parse::<T>(&bytes)).transpose()
}

/// Writes `value` to `dir`, replacing what was there in one step.
///
/// # Errors
/// [`SettingsError::Encode`] or [`SettingsError::Write`].
pub fn write<T: Setting>(
    storage: &dyn SettingsStorage,
    dir: &Path,
    value: &T,
) -> Result<(), SettingsError> {
    let json = serde_json::to_vec_pretty(value).map_err(|source| SettingsError::Encode {
        key: T::KEY,
        source,
    })?;
    storage
        .write(&setting_path::<T>(dir), &json)
        .map_err(|source| SettingsError::Write {
            key: T::KEY,
            source,
        })
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail loudly")]
mod tests {
    use serde::Deserialize;

    use super::*;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Volume {
        level: u8,
        loud: bool,
    }

    impl Default for Volume {
        fn default() -> Self {
            Self {
                level: 50,
                loud: false,
            }
        }
    }

    impl Setting for Volume {
        const KEY: &'static str = "volume";

        fn sanitised(self) -> Self {
            Self {
                level: self.level.min(100),
                ..self
            }
        }
    }

    #[test]
    fn each_setting_has_its_own_file_named_by_its_key() {
        assert_eq!(
            setting_path::<Volume>(Path::new("/data/photon")),
            Path::new("/data/photon/settings-volume.json")
        );
    }

    #[test]
    fn a_file_missing_a_field_keeps_the_fields_it_has() {
        let read = parse::<Volume>(br#"{"loud": true}"#);
        assert_eq!(
            read.ok(),
            Some(Volume {
                level: 50,
                loud: true
            })
        );
    }

    #[test]
    fn a_value_read_from_a_file_is_brought_into_range() {
        let read = parse::<Volume>(br#"{"level": 250}"#);
        assert_eq!(read.ok().map(|volume| volume.level), Some(100));
    }

    #[test]
    fn a_file_that_is_not_json_names_the_setting() {
        let error = parse::<Volume>(b"not json").err();
        assert!(
            matches!(error, Some(SettingsError::Parse { key: "volume", .. })),
            "{error:?}"
        );
    }

    #[test]
    fn what_is_written_reads_back() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let chosen = Volume {
            level: 80,
            loud: true,
        };
        write(&PlatformStorage, dir.path(), &chosen).expect("written");
        let both: [&dyn SettingsStorage; 2] = [&PlatformStorage, &FsStorage];
        for storage in both {
            assert_eq!(
                read::<Volume>(storage, dir.path()).ok().flatten(),
                Some(chosen.clone())
            );
        }
        assert_eq!(
            read::<Volume>(&FsStorage, &dir.path().join("elsewhere"))
                .ok()
                .flatten(),
            None
        );
    }
}

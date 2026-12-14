//! Keeping each setting in its own small JSON file beside the session metadata.
//!
//! The format and the errors are photon-core's; this is the Bevy side: the folder as a
//! resource, and the systems that read a resource at start-up and write it when it changes.
//! In the browser each file is a `localStorage` key of the same name
//! ([`crate::platform::read_session_meta`]).

use std::path::{Path, PathBuf};

use bevy::prelude::*;

pub use photon_core::settings::{Setting, SettingsError, SettingsStorage, parse, setting_path};

/// The folder the settings' files are kept in. `None` keeps them in memory only, as in tests
/// and on a system with no data directory.
#[derive(Resource, Debug, Default, Clone, PartialEq, Eq)]
pub struct SettingsDir(pub Option<PathBuf>);

/// The platform's session metadata: files on disk, `localStorage` in the browser.
#[derive(Debug, Default, Clone, Copy)]
pub struct PlatformStorage;

impl SettingsStorage for PlatformStorage {
    fn read(&self, path: &Path) -> std::io::Result<Option<Vec<u8>>> {
        crate::platform::read_session_meta(path)
    }

    fn write(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        crate::platform::write_session_meta(path, bytes)
    }
}

/// A [`Setting`] kept as a Bevy resource.
pub trait ResourceSetting:
    Setting + Resource + bevy::ecs::component::Component<Mutability = bevy::ecs::component::Mutable>
{
}

impl<T> ResourceSetting for T where
    T: Setting
        + Resource
        + bevy::ecs::component::Component<Mutability = bevy::ecs::component::Mutable>
{
}

/// `T` read from `dir`, or `None` when it was never saved.
///
/// # Errors
/// [`SettingsError::Read`] or [`SettingsError::Parse`].
pub fn read<T: Setting>(dir: &Path) -> Result<Option<T>, SettingsError> {
    photon_core::settings::read::<T>(&PlatformStorage, dir)
}

/// Writes `value` to `dir`, replacing what was there in one step.
///
/// # Errors
/// [`SettingsError::Encode`] or [`SettingsError::Write`].
pub fn write<T: Setting>(dir: &Path, value: &T) -> Result<(), SettingsError> {
    photon_core::settings::write(&PlatformStorage, dir, value)
}

/// Reads `T` before start-up. A file that cannot be read leaves the defaults, and says so.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub(super) fn load<T: ResourceSetting>(dir: Res<SettingsDir>, mut value: ResMut<T>) {
    let Some(dir) = &dir.0 else {
        return;
    };
    match read::<T>(dir) {
        Ok(Some(read)) => {
            tracing::debug!(key = T::KEY, "settings.load");
            *value = read;
        }
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(key = T::KEY, %error, "settings.load failed; using the defaults");
        }
    }
}

/// Writes `T` when it changed. The first run only notes what was loaded, so starting the app
/// writes nothing.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub(super) fn save<T: ResourceSetting>(
    dir: Res<SettingsDir>,
    value: Res<T>,
    mut saved: Local<Option<T>>,
) {
    if saved.as_ref() == Some(&*value) {
        return;
    }
    let first = saved.is_none();
    *saved = Some(value.clone());
    if first {
        return;
    }
    let Some(dir) = &dir.0 else {
        return;
    };
    match write(dir, &*value) {
        Ok(()) => tracing::info!(key = T::KEY, "settings.saved"),
        Err(error) => tracing::warn!(key = T::KEY, %error, "settings.save failed"),
    }
}

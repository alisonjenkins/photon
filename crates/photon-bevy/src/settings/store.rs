//! Where the core keeps each setting: its own small JSON file beside the session metadata.
//!
//! The format, the errors and the reading and writing are photon-core's; this is the
//! platform's storage it uses. In the browser each file is a `localStorage` key of the same
//! name ([`crate::platform::read_session_meta`]).

use std::path::{Path, PathBuf};

use bevy::prelude::*;

use photon_core::settings::SettingsStorage;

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

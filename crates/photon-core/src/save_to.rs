//! Where a saved file goes: a folder on a desktop, or to the browser from a page.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use photon_api::media::SavedFile;

use crate::saved_file::write_private;
use crate::saved_file::write_received;

/// Hands a file with this name and these bytes to the browser, which saves it.
pub type HandOver = dyn Fn(&str, &[u8]) -> io::Result<()> + Send + Sync;

/// Where a saved file goes.
pub enum SaveTo {
    Folder(PathBuf),
    /// The browser gives it a free name in a folder of its own choice, and tells nobody where.
    Browser(Arc<HandOver>),
}

impl SaveTo {
    /// Save `bytes`, which somebody sent, as `name`, which must be a safe one, or a free name like it.
    ///
    /// # Errors
    /// The file cannot be written, or the browser does not take it.
    pub fn save(&self, name: &str, bytes: &[u8]) -> io::Result<SavedFile> {
        match self {
            Self::Folder(folder) => write_received(folder, name, bytes).map(|path| kept(name, path)),
            Self::Browser(take) => take(name, bytes).map(|()| SavedFile::handed_over(name)),
        }
    }

    /// [`Self::save`], for a file only this computer's user may read where Photon can say so.
    ///
    /// # Errors
    /// As [`Self::save`].
    pub fn save_private(&self, name: &str, bytes: &[u8]) -> io::Result<SavedFile> {
        match self {
            Self::Folder(folder) => write_private(folder, name, bytes).map(|path| kept(name, path)),
            Self::Browser(_) => self.save(name, bytes),
        }
    }
}

/// The file at `path`, asked for as `name`.
fn kept(name: &str, path: PathBuf) -> SavedFile {
    let saved: Arc<str> = path
        .file_name()
        .map_or_else(|| name.into(), |saved| saved.to_string_lossy().into());
    SavedFile::new(saved, path)
}

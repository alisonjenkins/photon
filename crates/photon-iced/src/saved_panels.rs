//! The panel sizes a person dragged, kept between launches beside the session's metadata.

use photon_api::PhotonCore;
use photon_core::runtime::read_session_meta;
use photon_core::runtime::write_session_meta;

use crate::panels::PanelPrefs;
use crate::panels::PrefsSaver;
use crate::shell::Shell;

/// `shell` with the panel sizes the last run saved, and saving them as they change.
#[must_use]
pub fn with_saved_panels<C: PhotonCore>(shell: Shell<C>) -> Shell<C> {
    let Some(path) = photon_core::paths::default_session_meta_path()
        .map(|path| path.with_file_name("panels-iced.json"))
    else {
        return shell;
    };
    let prefs = match read_session_meta(&path) {
        Ok(Some(bytes)) => PanelPrefs::parse(&bytes),
        Ok(None) => PanelPrefs::default(),
        Err(error) => {
            tracing::warn!(%error, "could not read the panel sizes");
            PanelPrefs::default()
        }
    };
    shell.with_panel_prefs(
        prefs,
        PrefsSaver::new(move |prefs| {
            if let Err(error) = write_session_meta(&path, &prefs.to_bytes()) {
                tracing::warn!(%error, "could not save the panel sizes");
            }
        }),
    )
}

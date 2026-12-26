//! What the programs wire alike.
//!
//! That is where files go, what opens them, and what plays the videos, songs and voice messages
//! in the chat, for every back-end the desktop bin has. The panel sizes kept between launches
//! are for the browser's too.

#[cfg(feature = "bin")]
use std::sync::Arc;

use photon_api::PhotonCore;
#[cfg(feature = "bin")]
use photon_core::Core;
use photon_core::runtime::read_session_meta;
use photon_core::runtime::write_session_meta;

use crate::panels::PanelPrefs;
use crate::panels::PrefsSaver;
use crate::shell::Shell;

/// Save files to the desktop's Downloads folder, open them with its default app, and play
/// videos and voice messages.
#[cfg(feature = "bin")]
pub fn use_files_and_clips<P>(core: &Core<P>) {
    core.use_downloads(
        photon_native::files::downloads_dir(),
        Arc::new(photon_native::files::open_with_desktop),
    );
    core.use_file_shower(Arc::new(photon_native::files::show_in_folder));
    // Videos and voice messages play only where their decoder can be confined; elsewhere they are files.
    #[cfg(target_os = "linux")]
    {
        let voice = photon_native::voice_player::SandboxedVoicePlayer::default();
        let videos = photon_native::video_player::SandboxedVideoPlayer::beside(&voice);
        core.use_video_player(Arc::new(videos));
        core.use_video_reader(Arc::new(photon_native::video_reader::SandboxedVideoReader));
        core.use_voice_player(Arc::new(voice));
    }
}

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

//! Where files go, what opens them, and what plays the videos, songs and voice messages in the
//! chat, for every back-end the desktop bin has.

use std::sync::Arc;

use photon_core::Core;

/// Save files to the desktop's Downloads folder, open them with its default app, and play
/// videos and voice messages.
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

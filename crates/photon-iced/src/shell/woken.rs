//! The core's wakes. In a call nearly all of them say only that a video has a new picture, up
//! to 30 times a second, so such a wake hands the pictures to their tiles and leaves the rest
//! of the window alone.

use iced::Task;
use photon_api::PhotonCore;
use photon_platform::ui_wake;
use photon_platform::ui_wake::Waiting;

use super::Message;
use super::Shell;

impl<C: PhotonCore> Shell<C> {
    /// The core asked for a frame.
    pub(super) fn woken(&mut self) -> Task<Message> {
        match ui_wake::frame_started() {
            Waiting::Anything => self.copy_core(),
            Waiting::Pictures => self.new_pictures(),
        }
    }

    /// Hand each video's newest picture to its tile. A video's first picture also changes what
    /// is on the stage, which the watch party, the windows and the timeline's height follow,
    /// so it is treated as any other change. A camera nobody sees is found here too: when its
    /// window is hidden, pictures may be all that wakes the shell.
    fn new_pictures(&mut self) -> Task<Message> {
        let before = self.gui.call.video().pictures().count();
        self.show_call_frames();
        self.show_video_picture();
        self.show_tile_sights();
        if self.gui.call.video().pictures().count() == before {
            return Task::none();
        }
        tracing::debug!(before, "the videos with a picture changed");
        self.copy_core()
    }
}

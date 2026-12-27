//! The core's wakes. In a call nearly all of them say only that a video has a new picture, up
//! to 30 times a second, so such a wake hands the pictures to their tiles and leaves the rest
//! of the window alone. While a window is open it does so without a message, as iced builds
//! every window again after each one: see [`crate::picture_wakes`].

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

    /// [`Self::woken`] from inside a window, with no message: puts the new pictures in the tiles
    /// that are built already. Whether anything else waits, for which the window is to be built
    /// again.
    pub(super) fn woken_in_place(&self) -> bool {
        if ui_wake::frame_started() == Waiting::Anything {
            return true;
        }
        let mut call = self.gui.call.video().in_place();
        self.core.show_frames(&mut call);
        let mut video = self.gui.timeline.videos.frames.in_place();
        self.core.show_video(&mut video);
        self.show_tile_sights();
        call.left_over || video.left_over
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

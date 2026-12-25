//! Playing videos in the chat.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::video_messages::VideoMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn video_message(&mut self, message: VideoMsg) -> Task<Message> {
        let videos = &mut self.gui.timeline_area().videos;
        let asked = match message {
            VideoMsg::Play(key) => Some(self.core.play_video(&key, None)),
            VideoMsg::Pause => {
                self.core.pause_video();
                None
            }
            VideoMsg::Move { key, to } => {
                videos.hold(key, to);
                return Task::none();
            }
            VideoMsg::Moved => {
                let Some((key, to)) = videos.let_go() else {
                    return Task::none();
                };
                Some(self.core.play_video(&key, Some(to)))
            }
            VideoMsg::Asked => None,
        };
        self.refresh();
        asked.map_or_else(Task::none, |asked| {
            Task::perform(asked, |()| Message::Video(VideoMsg::Asked))
        })
    }

    /// Hand the newest picture of the video in hand to its row.
    pub(super) fn show_video_picture(&mut self) {
        self.core
            .show_video(&mut self.gui.timeline_area().videos.frames);
    }
}

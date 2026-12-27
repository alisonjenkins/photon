//! Playing videos in the chat.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::timeline::Attachment;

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
            VideoMsg::Larger(key) => {
                let shown = self.core.timeline().snapshot();
                let thread = self.core.thread().snapshot();
                let rows = shown.rows.iter().chain(thread.rows.iter());
                let mut found = rows.filter_map(|row| row.attachment.as_ref());
                let video = found.find(|video| {
                    matches!(video, Attachment::Video { key: its, .. } if **its == *key.as_str())
                });
                let Some(video) = video else {
                    return Task::none();
                };
                videos.enlarge(video.clone());
                (!videos.goes(&key)).then(|| self.core.play_video(&key, None))
            }
            VideoMsg::Close => {
                videos.close();
                None
            }
            VideoMsg::Toggle => {
                let Some(key) = videos.enlarged() else {
                    return Task::none();
                };
                let next = if videos.goes(&key) {
                    VideoMsg::Pause
                } else {
                    VideoMsg::Play(key)
                };
                return self.video_message(next);
            }
            VideoMsg::Skip { back } => {
                let key = videos.enlarged();
                let to = key.and_then(|key| Some((videos.skip(&key, back)?, key)));
                to.map(|(to, key)| self.core.play_video(&key, Some(to)))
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
        let frames = &mut self.gui.timeline_area().videos.frames;
        frames.settle();
        self.core.show_video(frames);
    }
}

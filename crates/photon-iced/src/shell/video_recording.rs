//! Recording videos for a chat.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::frontend::ComposerView;
use photon_api::video_recording::FilmSource;

use super::Message;
use super::Shell;
use crate::composer::FIELD_ID;
use crate::video_recording::VideoRecordingMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn video_recording(&mut self, message: VideoRecordingMsg) -> Task<Message> {
        // A button that was pressed goes away; the keys belong to the field again.
        let focus = || iced::widget::operation::focus(FIELD_ID);
        let next = match message {
            VideoRecordingMsg::Record(source) => Task::batch([focus(), self.record_video(source)]),
            VideoRecordingMsg::Opened | VideoRecordingMsg::Finished(None) => Task::none(),
            VideoRecordingMsg::Attach => Task::batch([focus(), self.finish_video()]),
            VideoRecordingMsg::Finished(Some((draft, video))) => {
                let shown = self.core.attach(&draft, video);
                self.gui.composer_area().show_draft(&draft, &shown);
                // The field was given a new place, and Enter sends the video.
                focus()
            }
            VideoRecordingMsg::Discard => {
                self.core.discard_video();
                focus()
            }
        };
        self.refresh();
        next
    }

    fn record_video(&self, source: FilmSource) -> Task<Message> {
        let Some(draft) = self.gui.composer.draft() else {
            return Task::none();
        };
        if self.gui.video_recording.waits_elsewhere(Some(draft)) {
            // It goes to the chat it was made for first.
            let again = Message::VideoRecording(VideoRecordingMsg::Record(source));
            return self.finish_video().chain(Task::done(again));
        }
        self.core.discard_voice();
        Task::perform(self.core.record_video(draft, source), |()| {
            Message::VideoRecording(VideoRecordingMsg::Opened)
        })
    }

    fn finish_video(&self) -> Task<Message> {
        Task::perform(self.core.finish_video(), |video| {
            Message::VideoRecording(VideoRecordingMsg::Finished(video))
        })
    }
}

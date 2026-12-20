//! Zooming the watched screen share with Ctrl+=, Ctrl+− and Ctrl+0, unless a text field has
//! the keys.

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::share_zoom::ZoomMsg;
use crate::share_zoom::typing_in_a_field;

/// A zoom key: zoom the watched screen unless a text field is being typed in.
pub(super) fn zoom_key_pressed(step: ZoomMsg) -> Task<Message> {
    iced::advanced::widget::operate(typing_in_a_field()).then(move |typing| {
        if typing {
            Task::none()
        } else {
            Task::done(Message::ZoomWatched(step))
        }
    })
}

impl<C: PhotonCore> Shell<C> {
    /// A zoom key no text field has: zoom the watched screen.
    pub(super) fn zoom_watched(&mut self, step: ZoomMsg) -> Task<Message> {
        self.gui.call_area().zoom_key(step);
        Task::none()
    }
}

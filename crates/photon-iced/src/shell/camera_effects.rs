//! The call's background menu: blurring or replacing what is behind the person (spec 020).

use iced::Task;
use photon_api::PhotonCore;

use super::Message;
use super::Shell;
use crate::call_bar::BackgroundPick;

impl<C: PhotonCore> Shell<C> {
    /// Do what `pick` says to the camera's picture. It applies at once, in a call or out of one.
    /// The menu closes, but not for the colours, which a person steps through to compare.
    pub(super) fn pick_background(&mut self, pick: BackgroundPick) -> Task<Message> {
        if !matches!(pick, BackgroundPick::Colours(_)) {
            self.gui.call_area().close_bar_menu();
        }
        let effects = self.core.camera_effects().snapshot();
        let Some(edit) = pick.edit(&effects) else {
            tracing::debug!(
                ?pick,
                "background pick ignored: that picture is no longer offered"
            );
            return Task::none();
        };
        drop(effects);
        if let Err(refused) = self
            .core
            .edit_camera_effect(edit)
        {
            tracing::warn!(?pick, %refused, "background refused");
        }
        Task::none()
    }
}

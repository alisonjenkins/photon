//! The call's background menu: blurring or replacing what is behind the person (spec 020).

use iced::Task;
use photon_api::PhotonCore;
use photon_api::camera_effects::CameraEffectEdit;

use super::Message;
use super::Shell;
use crate::call_bar::BackgroundPick;

impl<C: PhotonCore> Shell<C> {
    /// Put `pick` behind the person. It applies at once, in a call or out of one.
    pub(super) fn pick_background(&self, pick: BackgroundPick) -> Task<Message> {
        let effects = self.core.camera_effects().snapshot();
        let Some(effect) = pick.effect(&effects) else {
            tracing::debug!(
                ?pick,
                "background pick ignored: that picture is no longer offered"
            );
            return Task::none();
        };
        drop(effects);
        if let Err(refused) = self
            .core
            .edit_camera_effect(CameraEffectEdit::Effect(effect))
        {
            tracing::warn!(?pick, %refused, "background refused");
        }
        Task::none()
    }
}

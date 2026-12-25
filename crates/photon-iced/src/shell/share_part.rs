//! Sharing a part of a screen or window: what a press on its card asks of the core.

use iced::Task;
use photon_api::PhotonCore;
use photon_api::share_cut::ShareSends;

use super::Message;
use super::Shell;
use crate::share_part::SharePartMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn share_part(&mut self, message: SharePartMsg) -> Task<Message> {
        self.gui.call_area().close_bar_menu();
        self.gui.share_part.mark(match message {
            SharePartMsg::Mark(part) => Some(part),
            SharePartMsg::Open | SharePartMsg::Send(_) | SharePartMsg::Cancel => None,
        });
        let Some(call) = &self.joined else {
            tracing::debug!(?message, "share part ignored: no call is up");
            return Task::none();
        };
        let share = self.core.call().snapshot().local_share.clone();
        match message {
            SharePartMsg::Open if share.is_some() => self.core.choose_share_part(call, true),
            SharePartMsg::Open => self.core.start_part_share(call),
            SharePartMsg::Mark(_) => {}
            SharePartMsg::Send(part) => self.core.send_share_part(call, part),
            // A share that has sent nothing yet was only started for the part.
            SharePartMsg::Cancel
                if share.is_some_and(|share| share.cut.sends == ShareSends::Nothing) =>
            {
                self.core.stop_share(call);
            }
            SharePartMsg::Cancel => self.core.choose_share_part(call, false),
        }
        Task::none()
    }
}

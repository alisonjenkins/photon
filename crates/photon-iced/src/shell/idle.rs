//! Going idle and coming back: the desktop says, and the core shows the person as away while
//! they are online.

use std::sync::Arc;

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;

/// The latest idle change since the last ask: `Some(true)` went idle, `Some(false)` came
/// back.
pub type IdleNews = Arc<dyn Fn() -> Option<bool> + Send + Sync>;

impl<C: PhotonCore> Shell<C> {
    /// Hand the desktop's latest idle change to the core; the task sends any presence it
    /// changes.
    pub(super) fn follow_idle(&self) -> Task<Message> {
        let Some(change) = self.desktop_idle.as_ref().and_then(|idle| idle()) else {
            return Task::none();
        };
        // Nobody is waiting for a frame now. A call's threads would be: it hands its memory
        // back when it ends.
        if change && self.idle.is_some() {
            photon_native::allocator::release_soon("released memory while idle");
        }
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        self.core
            .notice_idle(session, change)
            .map_or_else(Task::none, |send| {
                Task::perform(send, |()| Message::CoreChanged)
            })
    }
}

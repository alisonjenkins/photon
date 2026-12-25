//! The groups of the person whose profile card is open.

use iced::Task;
use photon_api::PhotonCore;

use super::Held;
use super::Message;
use super::Shell;
use crate::groups::GroupsMsg;

impl<C: PhotonCore> Shell<C> {
    /// Offer, start or change a group of the person on the card.
    pub(super) fn groups(&mut self, message: GroupsMsg) -> Task<Message> {
        let task = match message {
            GroupsMsg::Done => Task::none(),
            GroupsMsg::Offer(offering) => {
                self.gui.profile_area_mut().groups.offer(offering);
                Task::none()
            }
            GroupsMsg::Set { name, within } => self.set_in_group(&name, within),
            GroupsMsg::Typed(typed) => {
                self.gui.profile_area_mut().groups.type_name(typed);
                Task::none()
            }
        };
        self.refresh();
        task
    }

    fn set_in_group(&self, name: &str, within: bool) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("group change ignored: nobody is signed in");
            return Task::none();
        };
        self.core
            .set_in_group(session, name, within)
            .map_or_else(Task::none, |change| {
                Task::perform(change, |()| Message::Groups(GroupsMsg::Done))
            })
    }
}

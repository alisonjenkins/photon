//! The room switcher card and the room keys: opening the card on the core's rows, moving in
//! it, and opening the room it picks or the room a step away.

use iced::Task;
use iced::advanced::widget::operation::Animation;
use iced::widget::operation::focus;
use iced::widget::operation::scrollable;
use iced::widget::operation::scrollable::AbsoluteOffset;
use photon_api::PhotonCore;
use photon_api::navigation::RoomStep;

use super::Held;
use super::Message;
use super::Shell;
use crate::composer;
use crate::switcher;
use crate::switcher::SwitcherMsg;
use crate::switcher::SwitcherRequest;

/// Scroll the switcher's rows to `down` from their top.
fn scroll_to(down: u16) -> Task<Message> {
    let offset = AbsoluteOffset {
        x: None,
        y: Some(f32::from(down)),
    };
    scrollable::scroll_to(switcher::LIST_ID, offset, Animation::Instant)
}

impl<C: PhotonCore> Shell<C> {
    /// Open the switcher on every room, search or move in it, or open the room it picks.
    pub(super) fn switcher(&mut self, message: SwitcherMsg) -> Task<Message> {
        if message == SwitcherMsg::Open {
            if !self.gui.switcher.is_open() {
                self.core.forget_people();
                // A request still running keeps its result, so the card shows how it ends.
                if !self.core.rooms().snapshot().start_dm.busy {
                    self.core.forget_dialog_results();
                }
                let listed = self.core.switcher("");
                self.gui.switcher.open(listed);
                self.refresh();
            }
            // The room it starts on can be far down the list.
            let down = self.gui.switcher.scroll().unwrap_or_default();
            return Task::batch([focus(switcher::SEARCH_ID), scroll_to(down)]);
        }
        match self.gui.switcher.update(message) {
            None => Task::none(),
            Some(SwitcherRequest::Search) => {
                let typed = self.gui.switcher.query().to_owned();
                let search = self.find_people(&typed);
                let listed = self.core.switcher(&typed);
                self.gui.switcher.found(listed);
                Task::batch([search, scroll_to(0)])
            }
            Some(SwitcherRequest::Scroll(down)) => scroll_to(down),
            Some(SwitcherRequest::Open(room)) => {
                tracing::info!("room switched");
                self.core.forget_people();
                // The next words typed are for the room just opened.
                Task::batch([
                    self.update(Message::OpenRoom(room)),
                    focus(composer::FIELD_ID),
                ])
            }
            Some(SwitcherRequest::LookUp(address)) => {
                self.core.forget_people();
                self.join_link(&address)
            }
            Some(SwitcherRequest::StartChat(user)) => {
                let Held::SignedIn(session) = &self.session else {
                    return Task::none();
                };
                tracing::info!("starting a direct message from the switcher");
                let start = self.core.start_dm(session, user.to_string());
                self.refresh();
                Task::perform(start, Message::DialogDone)
            }
        }
    }

    /// Close the card, and give the keys back to the composer.
    pub(super) fn close_switcher(&mut self) -> Task<Message> {
        self.core.forget_people();
        self.gui.switcher.close();
        focus(composer::FIELD_ID)
    }

    /// Open the room a step away from the open one, as a click on its row does.
    pub(super) fn step_room(&mut self, step: RoomStep) -> Task<Message> {
        self.core
            .step_room(step)
            .map_or_else(Task::none, |room| self.update(Message::OpenRoom(room)))
    }

    /// Take the core's switcher rows again while the card is open.
    pub(super) fn show_switcher(&mut self) {
        if self.gui.switcher.is_open() {
            let listed = self.core.switcher(self.gui.switcher.query());
            self.gui.switcher.refresh(listed);
        }
    }
}

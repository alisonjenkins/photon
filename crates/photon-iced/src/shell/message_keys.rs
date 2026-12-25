//! Acting on messages from the keyboard: a shortcut picks the newest message, the arrows pick
//! another, and single keys act on the picked one ([`MessageKey`]).

use iced::Task;
use iced::advanced::widget::operate;
use iced::widget::operation::focus;
use photon_api::PhotonCore;
use photon_api::message_keys::MessageKey;

use super::Message;
use super::Shell;
use crate::composer;
use crate::near_rows;
use crate::selection::SelectionMsg;
use crate::shortcuts::Pressed;
use crate::timeline::TimelineMsg;
use crate::timeline::actions_id;

impl<C: PhotonCore> Shell<C> {
    /// Pick the newest message, or the one before the picked one.
    pub(super) fn pick_message(&mut self) -> Task<Message> {
        self.step_message(true)
    }

    /// Whether `pressed` acts on the picked message, and what it starts. `None` while no
    /// message is picked, a card is open, or the key does nothing to a message.
    pub(super) fn message_key(&mut self, pressed: Pressed) -> Option<Task<Message>> {
        if !pressed.modifiers.is_empty() || self.gui.has_card() {
            return None;
        }
        let key = MessageKey::of(pressed.key)?;
        let area = self.gui.timeline_area();
        let row = area.keyed_row()?;
        if !key.works_on(row) {
            return Some(Task::none());
        }
        let event = row.event_id.clone()?;
        let message = match key {
            MessageKey::Older => return Some(self.step_message(true)),
            MessageKey::Newer => return Some(self.step_message(false)),
            MessageKey::Reply => Message::Timeline(TimelineMsg::Reply {
                event,
                sender: row.sender.clone(),
            }),
            MessageKey::Edit => Message::Timeline(TimelineMsg::Edit {
                event,
                body: row.body.clone(),
                cap: row.edit?,
            }),
            MessageKey::Thread => Message::Timeline(TimelineMsg::OpenThread(event)),
            MessageKey::React => Message::Timeline(TimelineMsg::PickEmoji(event)),
            MessageKey::Select if area.selection.is_on() => {
                Message::Selection(SelectionMsg::Toggle(event))
            }
            MessageKey::Select => Message::Selection(SelectionMsg::Start(event)),
            MessageKey::Delete => Message::Timeline(TimelineMsg::AskDelete {
                event,
                preview: row.body.clone(),
                cap: row.redact?,
            }),
            MessageKey::More => Message::Timeline(TimelineMsg::ToggleMenu(row.id.clone())),
        };
        // These go on somewhere else: the message box, the thread or the emoji card.
        if matches!(
            key,
            MessageKey::Reply | MessageKey::Edit | MessageKey::Thread | MessageKey::React
        ) {
            area.leave_keyed();
        }
        Some(self.update(message))
    }

    /// Escape while a message is picked and no card is open: close its menu, or else go back to
    /// writing.
    pub(super) fn leave_message(&mut self) -> Option<Task<Message>> {
        if self.gui.has_card() {
            return None;
        }
        let area = self.gui.timeline_area();
        if area.keyed_row().is_some() && area.close_menu() {
            return Some(Task::none());
        }
        if !area.leave_keyed() {
            return None;
        }
        Some(focus(composer::FIELD_ID))
    }

    /// Pick the message before the picked one, or after it, and bring it into view. Its "⋯"
    /// takes the keyboard, so that Tab goes on from there.
    fn step_message(&mut self, older: bool) -> Task<Message> {
        let area = self.gui.timeline_area();
        let was_picked = area.keyed_row().is_some();
        area.step_keyed(older);
        let Some(row) = area.keyed_row() else {
            return if was_picked {
                focus(composer::FIELD_ID)
            } else {
                Task::none()
            };
        };
        let actions = actions_id(&row.id);
        let focused = operate(near_rows::focus_on(actions)).discard();
        self.land().chain(focused)
    }
}

//! Typing or pasting with no text field focused: it goes to the composer, which takes the
//! focus for what follows.

use iced::Task;
use iced::clipboard;
use iced::keyboard::Modifiers;
use iced::keyboard::key::Code;
use iced::widget::text_editor::Action;
use iced::widget::text_editor::Edit;
use iced::window;
use photon_api::PhotonCore;
use photon_text::tr;

use super::Held;
use super::Message;
use super::Shell;
use crate::composer;
use crate::composer::CLIPBOARD_UNREADABLE;
use crate::composer::ComposerMsg;
use crate::composer::NOTHING_TO_PASTE;
use crate::send_files::At;
use crate::shortcuts;
use crate::shortcuts::Pressed;
use crate::typed::TypedMsg;

impl<C: PhotonCore> Shell<C> {
    /// Write what was typed in the composer, when it is there to be seen, and focus it.
    pub(super) fn typed(&mut self, message: TypedMsg) -> Task<Message> {
        match message {
            TypedMsg::Text { window, code, text } => {
                if !self.can_type(window) || code.is_some_and(|code| self.is_spoken_for(code)) {
                    return Task::none();
                }
                // Written at once, not after the focus moved: the next key may already be the
                // field's own, and must come after this one.
                let written: Vec<_> = text.chars().map(|c| self.write(c)).collect();
                Task::batch([focus(), Task::batch(written)])
            }
            TypedMsg::Paste(window) => {
                if !self.can_type(window) {
                    return Task::none();
                }
                self.paste_any()
            }
        }
    }

    /// As the field's own Ctrl+V: the clipboard's text, and a picture or files on it.
    pub(super) fn paste_any(&mut self) -> Task<Message> {
        let text = iced::clipboard::read_text().map(|read| {
            Message::Composer(match read {
                Ok(text) => ComposerMsg::Edit(Action::Edit(Edit::Paste(text))),
                Err(why) => ComposerMsg::PastedNoText(why),
            })
        });
        Task::batch([focus(), text, self.paste(At::Main)])
    }

    /// Say that there was no text to paste, unless a picture came instead.
    pub(super) fn pasted_no_text(&mut self, why: &clipboard::Error) -> Task<Message> {
        tracing::info!(?why, "no text on the clipboard");
        let composer = self.gui.composer_area();
        if composer.attachment().is_none() {
            composer.fail(
                tr(if *why == clipboard::Error::ContentNotAvailable {
                    NOTHING_TO_PASTE
                } else {
                    CLIPBOARD_UNREADABLE
                })
                .to_owned(),
            );
        }
        Task::none()
    }

    /// One character, as the field itself would write it.
    fn write(&mut self, c: char) -> Task<Message> {
        let edit = Action::Edit(Edit::Insert(c));
        self.update(Message::Composer(ComposerMsg::Edit(edit)))
    }

    /// Whether what is typed in `window` can go to the composer: it is on screen there, with
    /// nothing over it, and the keys are not for a picked message.
    fn can_type(&self, window: window::Id) -> bool {
        matches!(self.session, Held::SignedIn(_))
            && self.guarded.is_none()
            && self.gui.call.windows().call() != Some(window)
            && self.gui.call.window_view(window).is_none()
            && self.gui.own_window_of(window).is_none()
            && self.gui.composer_on_screen()
            && self.gui.timeline.keyed_row().is_none()
    }

    /// Whether the key `code`, pressed alone, already does something: a shortcut, or talking
    /// in a call.
    fn is_spoken_for(&self, code: Code) -> bool {
        let shortcut = shortcuts::key_of(code).is_some_and(|key| {
            [Modifiers::empty(), Modifiers::SHIFT].into_iter().any(|modifiers| {
                shortcuts::action(self.gui.keymap.keymap(), Pressed { key, modifiers }).is_some()
            })
        });
        let talk = self.core.voice().snapshot().prefs.push_to_talk;
        shortcut
            || (talk.on
                && self.joined.is_some()
                && crate::push_to_talk::talk_key(code) == Some(talk.key))
    }
}

fn focus() -> Task<Message> {
    iced::widget::operation::focus(composer::FIELD_ID)
}

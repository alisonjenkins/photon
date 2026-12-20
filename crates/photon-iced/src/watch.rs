//! The watch party around a watched screen (spec 017, rows 74 to 76).
//!
//! As Bevy's `chat_fold` has it, while a screen fills the stage the chat folds away, and a pill
//! at the stage's top right (or Ctrl+.) shows it again. The choice holds across watch parties
//! until the app closes.

use iced::Widget as _;
use iced::widget::{container, stack, text};
use iced::{Element, Fill};

use crate::focusable_button::focusable_button;
use crate::shell::Message;

/// How far the pill sits in from the stage's edges, as Bevy's `PILL_INSET`.
const PILL_INSET: f32 = 16.0;

/// What the watch party reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchMsg {
    /// The pill or Ctrl+.: fold the chat away, or show it.
    ToggleChat,
}

/// The watch party's state: whether a screen is watched and whether the user folded the chat.
#[derive(Debug)]
pub struct WatchArea {
    /// The user's choice; it only takes effect while [`Self::watching`].
    folded: bool,
    watching: bool,
}

impl Default for WatchArea {
    /// A watch party starts with the chat folded, as in Bevy.
    fn default() -> Self {
        Self {
            folded: true,
            watching: false,
        }
    }
}

impl WatchArea {
    /// Whether the chat is folded away now: only during a watch party.
    #[must_use]
    pub const fn chat_folded(&self) -> bool {
        self.watching && self.folded
    }

    /// Whether a screen fills the stage.
    #[must_use]
    pub const fn watching(&self) -> bool {
        self.watching
    }

    /// Note whether a screen fills the stage; whether that changed.
    pub const fn set_watching(&mut self, watching: bool) -> bool {
        let changed = self.watching != watching;
        self.watching = watching;
        changed
    }

    /// Apply `message`. Outside a watch party there is no chat to fold.
    pub fn update(&mut self, message: WatchMsg) {
        match message {
            WatchMsg::ToggleChat if self.watching => {
                self.folded = !self.folded;
                tracing::debug!(folded = self.folded, "watch party chat");
            }
            WatchMsg::ToggleChat => {}
        }
    }

    /// `stage` with the watch party's controls over it while a screen is watched.
    #[must_use]
    pub fn over_stage<'a>(&'a self, stage: Element<'a, Message>) -> Element<'a, Message> {
        if !self.watching {
            return stage;
        }
        let pill = focusable_button(
            text(pill_label(self.folded)),
            Message::Watch(WatchMsg::ToggleChat),
        );
        let corner = container(pill)
            .padding(PILL_INSET)
            .width(Fill)
            .height(Fill)
            .align_right(Fill)
            .align_top(Fill);
        stack![stage, corner].boxed()
    }
}

/// The pill's words: what pressing it does.
#[must_use]
pub const fn pill_label(folded: bool) -> &'static str {
    if folded { "Show chat" } else { "Hide chat" }
}

/// Ctrl+. (Cmd+. on a Mac) folds or shows the chat, as the core's default keymap has it.
#[must_use]
// Subscription::filter_map hands the event by value.
#[allow(clippy::needless_pass_by_value)]
pub fn fold_key(event: iced::keyboard::Event) -> Option<Message> {
    use iced::keyboard::{Event, Key};
    match event {
        Event::KeyPressed {
            key: Key::Character(c),
            modifiers,
            ..
        } if c == "." && modifiers.command() && !modifiers.shift() => {
            Some(Message::Watch(WatchMsg::ToggleChat))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chat_folds_only_while_a_screen_is_watched() {
        let mut area = WatchArea::default();
        assert!(!area.chat_folded());
        assert!(area.set_watching(true));
        assert!(area.chat_folded());
        assert!(!area.set_watching(true));
        assert!(area.set_watching(false));
        assert!(!area.chat_folded());
    }

    #[test]
    fn the_choice_holds_into_the_next_watch_party() {
        let mut area = WatchArea::default();
        area.set_watching(true);
        area.update(WatchMsg::ToggleChat);
        assert!(!area.chat_folded());
        area.set_watching(false);
        area.set_watching(true);
        assert!(!area.chat_folded());
    }

    #[test]
    fn outside_a_watch_party_the_toggle_does_nothing() {
        let mut area = WatchArea::default();
        area.update(WatchMsg::ToggleChat);
        area.set_watching(true);
        assert!(area.chat_folded());
    }

    #[test]
    fn the_pill_says_what_it_does() {
        assert_eq!(pill_label(true), "Show chat");
        assert_eq!(pill_label(false), "Hide chat");
    }

    #[test]
    fn ctrl_period_toggles_the_chat() {
        use iced::keyboard::{Event, Key, Location, Modifiers};
        let press = |key: &str, modifiers| Event::KeyPressed {
            key: Key::Character(key.into()),
            modified_key: Key::Character(key.into()),
            physical_key: iced::keyboard::key::Physical::Unidentified(
                iced::keyboard::key::NativeCode::Unidentified,
            ),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        };
        assert_eq!(
            fold_key(press(".", Modifiers::COMMAND)),
            Some(Message::Watch(WatchMsg::ToggleChat))
        );
        assert_eq!(fold_key(press(".", Modifiers::empty())), None);
        assert_eq!(fold_key(press(",", Modifiers::COMMAND)), None);
    }
}

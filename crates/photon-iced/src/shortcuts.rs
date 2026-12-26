//! Keyboard shortcuts: the core's keymap matched against key presses, and the shortcuts card.
//!
//! The keymap is the core's ([`photon_api::keymap::KeymapApi`]): which chord each action has,
//! how it is written and the card's lines. This module only turns iced's key events into
//! photon-api keys ([`key_press`]), builds the chord for the keymap's modifier style
//! ([`chord`]), and draws the card ([`ShortcutsArea`]) that Ctrl+/ opens. A chord matches
//! only with exactly its modifiers held, so Ctrl+K is not also Ctrl+Shift+K.

use iced::keyboard::key::{Code, Physical};
use iced::keyboard::{Event, Modifiers};
use iced::widget::{Column, column, container, row, scrollable, text, tooltip};
use iced::{Element, Fill, Fit, Widget as _};
use photon_api::frontend::KeymapView;
use photon_api::keymap::{Action, Key, KeyChord, KeymapVm, ModifierStyle};
use photon_api::keymap_search::find_shortcuts;
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// What the shortcuts card reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShortcutsMsg {
    /// Open the card, or close it.
    Toggle,
    /// Text typed into the search field.
    Search(String),
}

/// The id iced knows the card's search field by.
pub const SEARCH_FIELD: &str = "shortcuts.search";
/// Shown when no shortcut has the words typed.
pub const NOTHING_FOUND: &str = "No shortcut has those words.";

/// `button` with the keys that also do `action` over it, while the pointer rests on it and
/// `keymap` has any.
#[must_use]
pub fn with_keys<'a>(
    button: Element<'a, Message>,
    keymap: &KeymapVm,
    action: Action,
) -> Element<'a, Message> {
    let Some(keys) = keymap.label(action) else {
        return button;
    };
    tooltip(
        button,
        container(text(keys.to_owned()).size(look::size::SMALL))
            .padding([4, 8])
            .style(look::raised),
    )
    .position(tooltip::Position::Bottom)
    .gap(4)
    .boxed()
}

/// A key that went down, with the modifiers held: what the shell matches against the keymap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pressed {
    pub key: Key,
    pub modifiers: Modifiers,
}

/// The photon-api key a physical key is, or `None` for one no shortcut uses. The physical key
/// is read, not the character it types, so a chord means the same key on every layout and
/// with Shift held.
#[must_use]
pub const fn key_of(code: Code) -> Option<Key> {
    Some(match code {
        Code::KeyA => Key::A,
        Code::KeyB => Key::B,
        Code::KeyC => Key::C,
        Code::KeyD => Key::D,
        Code::KeyE => Key::E,
        Code::KeyF => Key::F,
        Code::KeyG => Key::G,
        Code::KeyH => Key::H,
        Code::KeyI => Key::I,
        Code::KeyJ => Key::J,
        Code::KeyK => Key::K,
        Code::KeyL => Key::L,
        Code::KeyM => Key::M,
        Code::KeyN => Key::N,
        Code::KeyO => Key::O,
        Code::KeyP => Key::P,
        Code::KeyQ => Key::Q,
        Code::KeyR => Key::R,
        Code::KeyS => Key::S,
        Code::KeyT => Key::T,
        Code::KeyU => Key::U,
        Code::KeyV => Key::V,
        Code::KeyW => Key::W,
        Code::KeyX => Key::X,
        Code::KeyY => Key::Y,
        Code::KeyZ => Key::Z,
        Code::Digit0 => Key::Digit0,
        Code::Digit1 => Key::Digit1,
        Code::Digit2 => Key::Digit2,
        Code::Digit3 => Key::Digit3,
        Code::Digit4 => Key::Digit4,
        Code::Digit5 => Key::Digit5,
        Code::Digit6 => Key::Digit6,
        Code::Digit7 => Key::Digit7,
        Code::Digit8 => Key::Digit8,
        Code::Digit9 => Key::Digit9,
        Code::ArrowUp => Key::ArrowUp,
        Code::ArrowDown => Key::ArrowDown,
        Code::ArrowLeft => Key::ArrowLeft,
        Code::ArrowRight => Key::ArrowRight,
        Code::Slash => Key::Slash,
        Code::Period => Key::Period,
        Code::Comma => Key::Comma,
        Code::Equal => Key::Equal,
        Code::Minus => Key::Minus,
        Code::Escape => Key::Escape,
        Code::Enter => Key::Enter,
        Code::Space => Key::Space,
        Code::Tab => Key::Tab,
        Code::F11 => Key::F11,
        _ => return None,
    })
}

/// Whether Shift is held, when the keys held with others change.
#[must_use]
// Subscription::filter_map hands the event by value.
#[allow(clippy::needless_pass_by_value)]
pub fn shift_change(event: Event) -> Option<Message> {
    let Event::ModifiersChanged(modifiers) = event else {
        return None;
    };
    Some(Message::ShiftHeld(modifiers.shift()))
}

/// The key a press is, for the shell to match, or `None` for a key no shortcut uses, a
/// release, or a key held down and repeating.
#[must_use]
// Subscription::filter_map hands the event by value.
#[allow(clippy::needless_pass_by_value)]
pub fn key_press(event: Event) -> Option<Message> {
    let Event::KeyPressed {
        physical_key: Physical::Code(code),
        modifiers,
        repeat,
        ..
    } = event
    else {
        return None;
    };
    // An arrow held down goes on from message to message.
    let steps = matches!(code, Code::ArrowUp | Code::ArrowDown) && modifiers.is_empty();
    if repeat && !steps {
        return None;
    }
    key_of(code).map(|key| Message::Pressed(Pressed { key, modifiers }))
}

/// The chord `pressed` is, written for `style`: its "Ctrl" is Control on a PC and Command on
/// a Mac. `None` while the other command key is held, which no chord uses.
#[must_use]
pub fn chord(pressed: Pressed, style: ModifierStyle) -> Option<KeyChord> {
    let modifiers = pressed.modifiers;
    let (primary, other) = match style {
        ModifierStyle::Pc => (modifiers.control(), modifiers.logo()),
        ModifierStyle::Mac => (modifiers.logo(), modifiers.control()),
    };
    if other {
        return None;
    }
    Some(KeyChord {
        key: pressed.key,
        primary,
        alt: modifiers.alt(),
        shift: modifiers.shift(),
    })
}

/// The action `pressed` fires in `keymap`, if any.
#[must_use]
pub fn action(keymap: &KeymapVm, pressed: Pressed) -> Option<Action> {
    chord(pressed, keymap.style).and_then(|chord| keymap.bound_to(chord))
}

/// The shortcuts card: the core's keymap, and whether the card is open.
#[derive(Debug, Default)]
pub struct ShortcutsArea {
    shown: KeymapVm,
    open: bool,
    /// What is typed in the search field.
    search: String,
}

impl KeymapView for ShortcutsArea {
    fn show_keymap(&mut self, keymap: &KeymapVm) {
        self.shown = keymap.clone();
    }
}

impl ShortcutsArea {
    /// The keymap the core last showed, for the shell to match key presses against.
    #[must_use]
    pub const fn keymap(&self) -> &KeymapVm {
        &self.shown
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    pub fn update(&mut self, message: ShortcutsMsg) {
        match message {
            ShortcutsMsg::Toggle => {
                self.open = !self.open;
                self.search.clear();
            }
            ShortcutsMsg::Search(typed) => self.search = typed,
        }
    }

    /// The line under the title: how the card closes.
    #[must_use]
    pub fn hint(&self) -> String {
        let toggle = self
            .shown
            .label(Action::ShortcutsHelp)
            .map_or_else(String::new, |keys| tr!("{keys} or ", keys = keys));
        format!("{toggle}{}", tr!("Esc closes this card."))
    }

    /// The card while it is open: a field that searches it, then each section's
    /// title, with its keys and what they do.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        if !self.open {
            return None;
        }
        let close = Message::Shortcuts(ShortcutsMsg::Toggle);
        let mut lines = Column::<Element<'_, Message>>::new().spacing(4);
        let found = find_shortcuts(&self.shown.help, &self.search);
        if found.is_empty() {
            lines = lines.push(text(tr(NOTHING_FOUND)).boxed());
        }
        for (section, rows) in found {
            lines = lines.push(text(section.title).size(18).boxed());
            for line in rows {
                lines = lines.push(
                    row![
                        text(line.description).width(Fill),
                        text(line.keys.as_str()),
                    ]
                    .spacing(16)
                    .boxed(),
                );
            }
        }
        let search = text_input(tr!("Search shortcuts"), self.search.clone())
            .id(SEARCH_FIELD)
            .on_input(|typed| Message::Shortcuts(ShortcutsMsg::Search(typed)))
            .style(look::field);
        let card = column![
            text(tr!("Keyboard shortcuts")).size(24),
            text(self.hint()),
            search,
            scrollable(lines).height(Fit.max(480)),
            focusable_button(text(tr!("Close")), close),
        ]
        .spacing(8);
        Some(
            container(card)
                .padding(16)
                .width(Fit.max(560))
                .style(container::bordered_box)
                .boxed(),
        )
    }
}

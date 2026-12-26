//! The banner over the timeline with the room's pinned messages, and Pin in a message's menu.
//!
//! The banner shows one pin at a time, the newest first. A press goes to that message and
//! brings up the next pin, so pressing on goes through them all. Hide puts the banner away
//! until what is pinned changes.

use std::collections::HashMap;

use iced::Alignment;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::pins::PinnedRow;
use photon_api::pins::PinnedVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;
use crate::trust;

/// The menu line that pins a message.
pub const PIN: &str = "Pin";
/// The menu line that unpins one.
pub const UNPIN: &str = "Unpin";
/// The button that puts the banner away until the pins change.
pub const HIDE_PINS: &str = "Hide";

/// Something about pinned messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinsMsg {
    /// What is pinned was read or changed, and is to be followed on when `true`.
    Followed(bool),
    /// Put the banner away until what is pinned changes.
    Hide,
    /// Pin a message of the open room, or unpin it.
    Set { event: EventId, pinned: bool },
    /// The homeserver took a change, or did not.
    Changed(bool),
    /// Go to this pinned message, and show the next pin.
    Show(EventId),
}

/// The banner as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct PinsArea {
    vm: Option<PinnedVm>,
    /// The pin on show, counted from the newest.
    at: usize,
    /// What was pinned in each room whose banner was put away.
    hidden: HashMap<RoomId, Vec<EventId>>,
}

impl PinsArea {
    /// Show what is pinned in the open room.
    pub fn show(&mut self, vm: Option<&PinnedVm>) {
        if self.vm.as_ref().map(events) != vm.map(events) {
            self.at = 0;
        }
        self.vm = vm.cloned();
    }

    /// Put the banner away until what is pinned changes.
    pub fn hide(&mut self) {
        if let Some(vm) = &self.vm {
            self.hidden.insert(vm.room.clone(), events(vm));
        }
    }

    /// Bring up the pin after the one on show, and the first after the last.
    pub fn next(&mut self) {
        let next = self.at.saturating_add(1);
        let last = self.vm.as_ref().map_or(0, |vm| vm.messages.len());
        self.at = if next < last { next } else { 0 };
    }

    /// Pin or Unpin for `event` in its menu; `None` when this account may not.
    #[must_use]
    pub fn offer(&self, event: &EventId) -> Option<(&'static str, Message)> {
        let vm = self.vm.as_ref().filter(|vm| vm.may_pin)?;
        let is_pinned = vm.is_pinned(event);
        let set = PinsMsg::Set {
            event: event.clone(),
            pinned: !is_pinned,
        };
        Some((if is_pinned { tr(UNPIN) } else { tr(PIN) }, Message::Pins(set)))
    }

    /// The pin on show and its place among how many; `None` while the banner is away.
    fn shown(&self) -> Option<(&PinnedRow, usize)> {
        let vm = self.vm.as_ref()?;
        if self.hidden.get(&vm.room) == Some(&events(vm)) {
            return None;
        }
        Some((vm.messages.get(self.at)?, vm.messages.len()))
    }

    /// Whether a message that `is_listed` does not know is pinned.
    #[must_use]
    pub fn any_but(&self, is_listed: impl Fn(&EventId) -> bool) -> bool {
        let mut pins = self.vm.iter().flat_map(|vm| vm.messages.iter());
        pins.any(|pin| !is_listed(&pin.event))
    }

    /// The banner; `None` when nothing is pinned, and while it is put away.
    #[must_use]
    pub fn banner(&self) -> Option<Element<'_, Message>> {
        let (pin, pins) = self.shown()?;
        let title = if pins == 1 {
            tr!("Pinned message").to_owned()
        } else {
            let at = self.at.saturating_add(1);
            tr!("Pinned message {at} of {pins}", at = at, pins = pins)
        };
        let words = pin.sender.as_ref().map_or_else(
            || pin.text.to_string(),
            |sender| format!("{sender}: {}", pin.text),
        );
        // The words stay on one line; what does not fit is cut off at the button's edge.
        let words = container(text(words).size(look::size::BODY).wrapping(text::Wrapping::None))
            .width(Fill)
            .clip(true);
        let title = text(title).size(look::size::SMALL).style(look::accent_text);
        let title = row![title.boxed()]
            .spacing(8)
            .extend(pin.trust.map(trust::mark));
        let open = focusable_button(
            column![title, words].spacing(2),
            Message::Pins(PinsMsg::Show(pin.event.clone())),
        )
        .width(Fill)
        .padding([4, 10])
        .style(look::plain_row);
        let hide = focusable_button(
            text(tr(HIDE_PINS)).size(look::size::SMALL),
            Message::Pins(PinsMsg::Hide),
        )
        .style(look::ghost);
        Some(
            container(row![open, hide].spacing(4).align_y(Alignment::Center))
                .padding(2)
                .width(Fill)
                .style(look::raised)
                .boxed(),
        )
    }
}

fn events(vm: &PinnedVm) -> Vec<EventId> {
    vm.messages.iter().map(|pin| pin.event.clone()).collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn vm(pins: &[&str]) -> PinnedVm {
        PinnedVm {
            room: RoomId::new("!room:example.org"),
            messages: pins
                .iter()
                .map(|event| PinnedRow {
                    event: EventId::new(*event),
                    sender: None,
                    text: Arc::from(*event),
                    trust: None,
                })
                .collect(),
            may_pin: false,
        }
    }

    fn on_show(area: &PinsArea) -> Option<&str> {
        area.shown().map(|(pin, _)| &*pin.text)
    }

    #[test]
    fn each_press_brings_up_the_next_pin_and_the_first_after_the_last() {
        let mut area = PinsArea::default();
        assert!(area.banner().is_none());
        area.show(Some(&vm(&["$2", "$1"])));
        assert_eq!(on_show(&area), Some("$2"));
        area.next();
        assert_eq!(on_show(&area), Some("$1"));
        area.show(Some(&vm(&["$2", "$1"])));
        assert_eq!(on_show(&area), Some("$1"), "the same pins start over");
        area.next();
        assert_eq!(on_show(&area), Some("$2"));

        area.next();
        area.show(Some(&vm(&["$3", "$2", "$1"])));
        assert_eq!(on_show(&area), Some("$3"), "a new pin is not shown first");
    }

    #[test]
    fn a_hidden_banner_comes_back_when_the_pins_change() {
        let mut area = PinsArea::default();
        area.show(Some(&vm(&["$1"])));
        area.hide();
        assert_eq!(on_show(&area), None);
        area.show(None);
        area.show(Some(&vm(&["$1"])));
        assert_eq!(on_show(&area), None, "leaving the room brought it back");
        area.show(Some(&vm(&["$2", "$1"])));
        assert_eq!(on_show(&area), Some("$2"));
    }

    #[test]
    fn pinning_is_offered_only_to_who_may() {
        let mut area = PinsArea::default();
        let event = EventId::new("$1");
        assert!(area.offer(&event).is_none());
        area.show(Some(&vm(&["$1"])));
        assert!(area.offer(&event).is_none());
        area.show(Some(&PinnedVm {
            may_pin: true,
            ..vm(&["$1"])
        }));
        let label = |event: &str| area.offer(&EventId::new(event)).map(|(label, _)| label);
        assert_eq!(label("$1"), Some(UNPIN));
        assert_eq!(label("$2"), Some(PIN));
    }
}

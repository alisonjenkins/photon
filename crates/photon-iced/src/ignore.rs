//! Ignoring someone from their profile card, and the card that lists who is ignored (spec 021
//! S9), opened from the privacy settings.
//!
//! Who is ignored is the core's ([`photon_api::ignore::IgnoreApi`]); this area mirrors it, and
//! holds only whether the card is open.

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use photon_api::UserId;
use photon_api::ignore::IgnoredVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// What ignoring people reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IgnoreMsg {
    /// Open the card of ignored people.
    Open,
    Close,
    Ignore(UserId),
    /// Stop ignoring someone.
    Hear(UserId),
    /// Ignore someone and turn down every invite from them.
    Refuse(UserId),
    /// The homeserver answered; the core has published what.
    Done,
}

const TITLE: &str = "Ignored people";
const NOBODY: &str = "You are not ignoring anyone.";
const READING: &str = "Reading who you ignore…";
const WORKING: &str = "Asking the server…";
const STOP: &str = "Stop ignoring";
const COST: &str = "Hides their messages and invites on all your devices. Undo it here or in Settings.";
const IGNORED: &str = "You are ignoring them, so you see none of their messages or invites.";

/// Who is ignored as the core last published it, and whether their card is open.
#[derive(Debug, Default)]
pub struct IgnoreArea {
    vm: IgnoredVm,
    open: bool,
}

impl IgnoreArea {
    /// Take the core's list. The card goes with the account that signs out.
    pub fn show(&mut self, vm: &IgnoredVm) {
        if vm.people.is_none() && self.vm.people.is_some() {
            self.open = false;
        }
        self.vm = vm.clone();
    }

    pub const fn set_open(&mut self, open: bool) {
        self.open = open;
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    /// The line on `user`'s profile card: whether they are ignored, and the button to change it.
    /// `None` until that is known.
    #[must_use]
    pub fn section(&self, user: &UserId) -> Option<Element<'_, Message>> {
        let ignored = self.vm.ignores(user)?;
        let mut lines = column![
            text(tr(if ignored { tr(IGNORED) } else { tr(COST) })).size(12),
            self.button(user, ignored)
        ]
        .spacing(4);
        if let Some(failure) = &self.vm.failure {
            lines = lines.push(text(failure.to_string()).size(12).boxed());
        }
        Some(lines.boxed())
    }

    /// The button for `user`, or what is going on while the homeserver is asked about them.
    fn button(&self, user: &UserId, ignored: bool) -> Element<'_, Message> {
        if self.vm.changing.as_ref() == Some(user) {
            return text(tr(WORKING)).size(12).boxed();
        }
        let (label, message) = if ignored {
            (tr(STOP), IgnoreMsg::Hear(user.clone()))
        } else {
            (tr!("Ignore"), IgnoreMsg::Ignore(user.clone()))
        };
        focusable_button(text(label).size(12), Message::Ignore(message)).boxed()
    }

    /// The card, or `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        if !self.open {
            return None;
        }
        let mut lines = column![text(tr(TITLE)).size(18)].spacing(12).width(360);
        match self.vm.people.as_deref() {
            None if self.vm.failure.is_none() => lines = lines.push(text(tr(READING)).boxed()),
            None => {}
            Some([]) => lines = lines.push(text(tr(NOBODY)).boxed()),
            Some(people) => {
                let people = people.iter().map(|user| {
                    row![
                        text(user.as_str()).width(Fill),
                        self.button(user, true)
                    ]
                    .spacing(8)
                    .align_y(Center)
                    .boxed()
                });
                lines = lines.push(scrollable(column(people).spacing(6)).boxed());
            }
        }
        if let Some(failure) = &self.vm.failure {
            lines = lines.push(text(failure.to_string()).boxed());
        }
        let close = focusable_button(text(tr!("Close")), Message::Ignore(IgnoreMsg::Close))
            .style(look::secondary);
        Some(lines.push(close.boxed()).boxed())
    }
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use std::sync::Arc;

    use iced_test::simulator;
    use photon_api::rooms::RoomsFailure;

    use super::*;

    fn eve() -> UserId {
        UserId::new("@eve:example.org")
    }

    fn area(vm: &IgnoredVm) -> IgnoreArea {
        let mut area = IgnoreArea::default();
        area.show(vm);
        area.set_open(true);
        area
    }

    fn card_shows(vm: &IgnoredVm, words: &str) -> bool {
        let area = area(vm);
        let card = area.card().unwrap_or_else(|| panic!("no card is drawn"));
        simulator(card).find(words).is_ok()
    }

    fn ignoring(people: Vec<UserId>) -> IgnoredVm {
        IgnoredVm {
            people: Some(Arc::from(people)),
            ..IgnoredVm::default()
        }
    }

    #[test]
    fn the_card_says_when_it_does_not_know_and_when_nobody_is_ignored() {
        assert!(card_shows(&IgnoredVm::default(), READING));
        assert!(card_shows(&ignoring(Vec::new()), NOBODY));
        let failed = IgnoredVm {
            failure: Some(RoomsFailure::SessionEnded),
            ..IgnoredVm::default()
        };
        assert!(!card_shows(&failed, READING));
        assert!(card_shows(&failed, &RoomsFailure::SessionEnded.to_string()));
    }

    #[test]
    fn someone_being_heard_again_has_no_button() {
        assert!(card_shows(&ignoring(vec![eve()]), STOP));
        let busy = IgnoredVm {
            changing: Some(eve()),
            ..ignoring(vec![eve()])
        };
        assert!(card_shows(&busy, WORKING));
        assert!(!card_shows(&busy, STOP));
    }

    #[test]
    fn a_profile_offers_nothing_until_it_is_known_who_is_ignored() {
        assert!(area(&IgnoredVm::default()).section(&eve()).is_none());
        assert!(area(&ignoring(Vec::new())).section(&eve()).is_some());
    }
}

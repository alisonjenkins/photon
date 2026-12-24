//! The leave card (spec 021 T041): asks before leaving a room, and says what that costs.
//!
//! The card is the core's ([`photon_api::leave::LeaveApi`]); this area mirrors and draws it.

use iced::Element;
use iced::Fit;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::leave::LeaveVm;
use photon_api::rooms::RoomsFailure;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// What leaving a room reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaveMsg {
    /// Open the card for a room.
    Ask(RoomId),
    /// Who else is in the room is known; the core has published it.
    Checked,
    /// The user said yes.
    Confirm,
    /// Make one of the people offered an admin.
    HandOver(UserId),
    /// They are an admin, or not; the core has published it.
    HandedOver,
    /// Close the card and stay.
    Keep,
    /// The room was left, or could not be.
    Left(Result<RoomId, RoomsFailure>),
}

const CHECKING: &str = "Checking who else is here…";
const ENDS_CALL: &str = "You are in this room's call, which you will leave too.";
const HAND_OVER: &str = "You can make someone an admin first:";
const HANDING_OVER: &str = "Making them an admin…";
const LEAVING: &str = "Leaving the room…";

/// The core's leave card as it was last published.
#[derive(Debug, Default)]
pub struct LeaveArea {
    card: Option<LeaveVm>,
}

impl LeaveArea {
    /// Take the core's card: `None` while it is closed.
    pub fn show(&mut self, card: Option<&LeaveVm>) {
        self.card = card.cloned();
    }

    /// Whether the card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// The button that opens the card for `room`.
    #[must_use]
    pub fn opener(room: RoomId) -> Element<'static, Message> {
        focusable_button(text("Leave room"), Message::Leave(LeaveMsg::Ask(room))).boxed()
    }

    /// The card, or `None` while it is closed. "Leave" shows only while the core would take it.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let card = self.card.as_ref()?;
        let mut lines = column![text(format!("Leave {}?", card.name)).size(18)].spacing(12);
        if card.checking {
            lines = lines.push(text(CHECKING).boxed());
        }
        if let Some(warning) = card.warning {
            lines = lines.push(text(warning.text()).boxed());
        }
        if let Some(name) = &card.new_admin {
            lines = lines.push(text(format!("{name} is an admin now.")).boxed());
        }
        if card.handing_over {
            lines = lines.push(text(HANDING_OVER).boxed());
        } else if !card.busy && !card.heirs.is_empty() {
            lines = lines.push(heirs(card));
        }
        if card.in_call {
            lines = lines.push(text(ENDS_CALL).boxed());
        }
        if let Some(failure) = &card.failure {
            lines = lines.push(text(failure.to_string()).boxed());
        }
        if card.busy {
            lines = lines.push(text(LEAVING).boxed());
        } else {
            let mut buttons = row![].spacing(8);
            if card.can_confirm() {
                buttons = buttons.push(
                    focusable_button(text("Leave"), Message::Leave(LeaveMsg::Confirm)).boxed(),
                );
            }
            buttons = buttons
                .push(focusable_button(text("Stay"), Message::Leave(LeaveMsg::Keep)).boxed());
            lines = lines.push(buttons.boxed());
        }
        Some(container(lines).padding(16).width(Fit.max(420)).boxed())
    }
}

/// A button for each person who can be made an admin.
fn heirs(card: &LeaveVm) -> Element<'_, Message> {
    let mut names = column![text(HAND_OVER).size(look::size::SMALL)].spacing(4);
    for heir in card.heirs.iter() {
        let pick = Message::Leave(LeaveMsg::HandOver(heir.user.clone()));
        names = names.push(
            focusable_button(text(&*heir.name).size(look::size::SMALL), pick)
                .width(iced::Fill)
                .padding([5, 10])
                .style(look::plain_row)
                .boxed(),
        );
    }
    names.boxed()
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use std::sync::Arc;

    use iced_test::simulator;
    use photon_api::leave::LeaveWarning;

    use super::*;

    fn card() -> LeaveVm {
        LeaveVm {
            room: RoomId::new("!a:example.org"),
            name: Arc::from("Book club"),
            checking: false,
            warning: None,
            heirs: Arc::default(),
            new_admin: None,
            handing_over: false,
            in_call: false,
            busy: false,
            failure: None,
        }
    }

    fn shown(card: &LeaveVm, words: &str) -> bool {
        let mut area = LeaveArea::default();
        area.show(Some(card));
        let view = area.card().unwrap_or_else(|| panic!("no card is drawn"));
        simulator(view).find(words).is_ok()
    }

    #[test]
    fn no_card_is_drawn_until_the_core_opens_one() {
        let area = LeaveArea::default();
        assert!(!area.is_open());
        assert!(area.card().is_none());
    }

    #[test]
    fn a_checked_card_names_the_room_and_offers_both_answers() {
        for words in ["Leave Book club?", "Leave", "Stay"] {
            assert!(shown(&card(), words), "the card does not show {words:?}");
        }
        assert!(!shown(&card(), CHECKING));
        assert!(!shown(&card(), ENDS_CALL));
    }

    #[test]
    fn leave_is_not_offered_while_checking_or_leaving() {
        let checking = LeaveVm {
            checking: true,
            ..card()
        };
        assert!(shown(&checking, CHECKING));
        assert!(!shown(&checking, "Leave"));
        assert!(shown(&checking, "Stay"));
        let busy = LeaveVm {
            busy: true,
            ..card()
        };
        assert!(shown(&busy, LEAVING));
        assert!(!shown(&busy, "Leave"));
        assert!(!shown(&busy, "Stay"));
    }

    #[test]
    fn the_card_says_what_leaving_costs_and_why_it_failed() {
        let card = LeaveVm {
            warning: Some(LeaveWarning::LastAdmin),
            in_call: true,
            failure: Some(RoomsFailure::SessionEnded),
            ..card()
        };
        assert!(shown(&card, LeaveWarning::LastAdmin.text()));
        assert!(shown(&card, ENDS_CALL));
        assert!(shown(&card, &RoomsFailure::SessionEnded.to_string()));
    }
}

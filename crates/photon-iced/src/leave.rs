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
use photon_api::leave::Heir;
use photon_api::leave::LeaveVm;
use photon_api::moderation::ModerationWarning;
use photon_api::rooms::RoomsFailure;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::panel_row::danger_row;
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
    /// Make this person, who was asked about, an admin.
    HandOver(UserId),
    /// They are an admin, or not; the core has published it.
    HandedOver,
    /// Close the card and stay.
    Keep,
    /// The room was left, or could not be.
    Left(Result<RoomId, RoomsFailure>),
    /// Ask before making this person an admin, or go back to the people offered.
    PickHeir(Option<UserId>),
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
    /// The person the user picked to make an admin, before the yes.
    picked: Option<UserId>,
}

impl LeaveArea {
    /// Take the core's card: `None` while it is closed.
    pub fn show(&mut self, card: Option<&LeaveVm>) {
        self.card = card.cloned();
        if self.picked_heir().is_none() {
            self.picked = None;
        }
    }

    /// Ask about making `user` an admin, or stop asking.
    pub fn pick(&mut self, user: Option<UserId>) {
        self.picked = user;
    }

    /// The person asked about, while the core still offers them.
    fn picked_heir(&self) -> Option<&Heir> {
        let user = self.picked.as_ref()?;
        let heirs = &self.card.as_ref()?.heirs;
        heirs.iter().find(|heir| heir.user == *user)
    }

    /// Whether the card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// The button that opens the card for `room`, called `label`.
    #[must_use]
    pub fn opener(label: &'static str, room: RoomId) -> Element<'static, Message> {
        danger_row(Icon::LogOut, label, Message::Leave(LeaveMsg::Ask(room)))
    }

    /// The card, or `None` while it is closed. "Leave" shows only while the core would take it.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let card = self.card.as_ref()?;
        let mut lines = column![text(tr!("Leave {room}?", room = card.name)).size(18)].spacing(12);
        if card.checking {
            lines = lines.push(text(tr(CHECKING)).boxed());
        }
        if let Some(warning) = card.warning {
            lines = lines.push(text(warning.text()).boxed());
        }
        if let Some(admin) = &card.new_admin {
            lines = lines.push(text(tr!("{person} is an admin now.", person = admin.name)).boxed());
            lines = lines.push(user_id(admin));
        }
        if card.handing_over {
            lines = lines.push(text(tr(HANDING_OVER)).boxed());
        } else if let Some(heir) = self.picked_heir().filter(|_| !card.busy) {
            lines = lines.push(question(heir));
        } else if !card.busy && !card.heirs.is_empty() {
            lines = lines.push(heirs(card));
        }
        if card.in_call {
            lines = lines.push(text(tr(ENDS_CALL)).boxed());
        }
        if let Some(failure) = &card.failure {
            lines = lines.push(text(failure.to_string()).boxed());
        }
        if card.busy {
            lines = lines.push(text(tr(LEAVING)).boxed());
        } else {
            let mut buttons = row![].spacing(8);
            if card.can_confirm() {
                buttons = buttons.push(
                    focusable_button(text(tr!("Leave")), Message::Leave(LeaveMsg::Confirm)).boxed(),
                );
            }
            buttons = buttons
                .push(focusable_button(text(tr!("Stay")), Message::Leave(LeaveMsg::Keep)).boxed());
            lines = lines.push(buttons.boxed());
        }
        Some(container(lines).padding(16).width(Fit.max(420)).boxed())
    }
}

/// A button for each person who can be made an admin.
fn heirs(card: &LeaveVm) -> Element<'_, Message> {
    let mut names = column![text(tr(HAND_OVER)).size(look::size::SMALL)].spacing(4);
    for heir in card.heirs.iter() {
        let pick = Message::Leave(LeaveMsg::PickHeir(Some(heir.user.clone())));
        let who = column![text(&*heir.name).size(look::size::SMALL), user_id(heir)];
        names = names.push(
            focusable_button(who, pick)
                .width(iced::Fill)
                .padding([5, 10])
                .style(look::plain_row)
                .boxed(),
        );
    }
    names.boxed()
}

/// The user id under a name.
fn user_id(heir: &Heir) -> Element<'_, Message> {
    text(heir.user.as_str())
        .size(look::size::SMALL)
        .style(look::faint_text)
        .boxed()
}

/// Whether to make `heir` an admin, which only they could undo.
fn question(heir: &Heir) -> Element<'_, Message> {
    let yes = LeaveMsg::HandOver(heir.user.clone());
    column![
        text(tr!("Make {person} an admin?", person = heir.name)),
        user_id(heir),
        text(ModerationWarning::Equals.text()).size(look::size::SMALL),
        row![
            focusable_button(text(tr!("Make admin")), Message::Leave(yes)),
            focusable_button(text(tr!("Back")), Message::Leave(LeaveMsg::PickHeir(None))),
        ]
        .spacing(8),
    ]
    .spacing(6)
    .boxed()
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
    fn people_with_one_name_are_told_apart_and_asked_about_before_the_yes() {
        let heir = |id: &str| Heir {
            user: UserId::new(id),
            name: Arc::from("Bob"),
        };
        let card = LeaveVm {
            warning: Some(LeaveWarning::LastAdmin),
            heirs: Arc::from([heir("@bob:example.org"), heir("@b0b:example.org")]),
            ..card()
        };
        let mut area = LeaveArea::default();
        area.show(Some(&card));
        let sent = |area: &LeaveArea, press: &str| {
            let view = area.card().unwrap_or_else(|| panic!("no card is drawn"));
            let mut ui = simulator(view);
            assert!(ui.click(press).is_ok(), "no {press:?} to press");
            ui.into_messages().collect::<Vec<_>>()
        };
        assert!(shown(&card, "@bob:example.org"));
        let other = UserId::new("@b0b:example.org");
        let pick = LeaveMsg::PickHeir(Some(other.clone()));
        assert_eq!(sent(&area, "@b0b:example.org"), [Message::Leave(pick)]);

        area.pick(Some(other.clone()));
        let yes = LeaveMsg::HandOver(other);
        assert_eq!(sent(&area, "Make admin"), [Message::Leave(yes)]);
        let back = LeaveMsg::PickHeir(None);
        assert_eq!(sent(&area, "Back"), [Message::Leave(back)]);

        area.show(None);
        area.show(Some(&card));
        assert!(area.picked.is_none(), "the next card starts from the list");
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

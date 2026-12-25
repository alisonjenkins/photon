//! The invite card (spec 017, T033, row 17): drawn in the timeline's place while the open
//! room is one the account is invited to, with Accept and Decline, which Tab reaches and Enter
//! or Space presses.

use iced::Element;
use iced::Widget as _;
use iced::widget::{Column, row, text};
use photon_api::RoomId;
use photon_api::rooms::{Membership, RoomOpenState, RoomRow, RoomsVm};
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::ignore::IgnoreMsg;
use crate::shell::Message;

/// The core's `MessageId::InviteNotice`.
const NOTICE: &str = "You are invited to join this room.";
const ACCEPT: &str = "Accept";
const DECLINE: &str = "Decline";
const REFUSE: &str = "Decline and ignore them";
const REFUSE_COST: &str = "Declines every invite from them, and hides their messages and new invites on all your devices. You can stop ignoring them in Settings.";
const JOINING: &str = "Joining… This can take a few minutes when the room is big.";
const DECLINING: &str = "Declining…";

/// The card for the open room, or `None` when the open room is not an unanswered invite.
#[must_use]
pub fn card<'a>(rows: &'a [RoomRow], state: &'a RoomsVm) -> Option<Element<'a, Message>> {
    let RoomOpenState::Invited { room } = &state.open else {
        return None;
    };
    let mut lines = Column::<Element<'a, Message>>::new().spacing(8);
    if let Some(row) = rows.iter().find(|row| row.id == *room) {
        lines = lines.push(text(row.name.as_ref()).size(18).boxed());
    }
    lines = lines.push(text(tr(NOTICE)).boxed());
    if let Some(inviter) = &state.inviter {
        lines = lines
            .push(text(inviter.from_line()).boxed())
            .push(text(inviter.known_line()).boxed());
        if let Some(message) = &inviter.message {
            lines = lines.push(text(tr!("They wrote: {message}", message = message)).boxed());
        }
    }
    let invite = &state.invite;
    lines = if invite.busy {
        lines.push(text(if invite.accepting { tr(JOINING) } else { tr(DECLINING) }).boxed())
    } else {
        lines.push(
            row![
                focusable_button(text(tr(ACCEPT)), Message::AnswerInvite(room.clone(), true)),
                focusable_button(text(tr(DECLINE)), Message::AnswerInvite(room.clone(), false)),
            ]
            .spacing(8)
            .boxed(),
        )
    };
    if let Some(inviter) = state.inviter.as_ref().filter(|_| !invite.busy) {
        let refuse = Message::Ignore(IgnoreMsg::Refuse(inviter.user.clone()));
        lines = lines
            .push(focusable_button(text(tr(REFUSE)), refuse).boxed())
            .push(text(tr(REFUSE_COST)).size(13).boxed());
    }
    if let Some(failure) = &invite.failure {
        lines = lines.push(text(failure.to_string()).boxed());
    }
    Some(lines.boxed())
}

/// The open invite that the list now shows as joined, here or on another device: the room
/// to open in the card's place.
#[must_use]
pub fn joined(rows: &[RoomRow], state: &RoomsVm) -> Option<RoomId> {
    let RoomOpenState::Invited { room } = &state.open else {
        return None;
    };
    if !state.loaded {
        return None;
    }
    rows.iter()
        .find(|row| row.id == *room && row.membership != Membership::Invited)
        .map(|row| row.id.clone())
}

#[cfg(test)]
mod tests {
    use photon_api::RoomId;
    use photon_api::rooms::{Membership, RoomOpenState, RoomRow, RoomsVm};

    use super::joined;

    fn invited(loaded: bool) -> RoomsVm {
        RoomsVm {
            open: RoomOpenState::Invited {
                room: RoomId::new("!a:example.org"),
            },
            loaded,
            ..RoomsVm::default()
        }
    }

    fn row(membership: Membership) -> RoomRow {
        RoomRow {
            membership,
            ..RoomRow::new(RoomId::new("!a:example.org"), "A")
        }
    }

    #[test]
    #[allow(clippy::expect_used)]
    fn the_card_names_the_invited_room() {
        let rows = [
            RoomRow::new(RoomId::new("!other:example.org"), "Other"),
            RoomRow {
                membership: Membership::Invited,
                ..RoomRow::new(RoomId::new("!a:example.org"), "Book club")
            },
        ];
        let state = invited(true);
        let card = super::card(&rows, &state).expect("an open invite has a card");
        let mut ui = iced_test::simulator(card);

        assert!(
            ui.find("Book club").is_ok(),
            "the card does not name the room"
        );
        assert!(ui.find("Other").is_err(), "the card names another room");
    }

    #[test]
    fn a_joined_invite_is_opened() {
        assert_eq!(
            joined(&[row(Membership::Joined)], &invited(true)),
            Some(RoomId::new("!a:example.org"))
        );
    }

    #[test]
    fn a_still_invited_room_is_not_opened() {
        assert_eq!(joined(&[row(Membership::Invited)], &invited(true)), None);
    }

    #[test]
    fn nothing_is_opened_before_the_list_loads() {
        assert_eq!(joined(&[row(Membership::Joined)], &invited(false)), None);
    }

    #[test]
    fn nothing_is_opened_without_an_open_invite() {
        let state = RoomsVm {
            loaded: true,
            ..RoomsVm::default()
        };
        assert_eq!(joined(&[row(Membership::Joined)], &state), None);
    }

    #[test]
    fn another_rooms_join_does_not_open_the_invite() {
        let other = RoomRow::new(RoomId::new("!b:example.org"), "B");
        assert_eq!(joined(&[other], &invited(true)), None);
    }
}

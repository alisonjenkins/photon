//! The join card (spec 021 T045): a room's address, what the room is, and Join.
//!
//! The area keeps only the address being typed. The core owns the rest
//! ([`photon_api::join::JoinApi`]); this area mirrors and draws it.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::Row;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::RoomId;
use photon_api::join::Entry;
use photon_api::join::JoinFailure;
use photon_api::join::JoinVm;
use photon_api::join::Requests;
use photon_api::join::RoomPreview;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_text::{tr, trn};

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::room_list::disc;
use crate::shell::Message;

/// The address field, which takes focus when the card opens.
pub const ADDRESS_FIELD: &str = "join-address";

/// The room's picture across.
const PICTURE: f32 = 48.0;

/// What the join card reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinMsg {
    /// Open the card empty.
    Open,
    /// Text typed into the address.
    Address(String),
    /// Look up the address typed: the button, or Enter in the field.
    LookUp,
    /// Open the card on the room this address or link names.
    Link(Arc<str>),
    /// A lookup ended; the core has published it.
    LookedUp,
    /// Join the room shown, or open it when the account is in it.
    Confirm,
    /// Text typed for the people who can let the account in.
    Reason(String),
    /// Ask them.
    Ask,
    /// Take that request back.
    TakeBack,
    /// Either ended; the core has published how.
    Asked,
    /// The join ended: the room to open, or `None` when the card says why not.
    Joined(Option<RoomId>),
    /// Close the card.
    Cancel,
}

/// The join card as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct JoinArea {
    card: Option<JoinVm>,
    address: String,
    /// What the people who can let the account in are told.
    reason: String,
}

const fn send(message: JoinMsg) -> Message {
    Message::Join(message)
}

impl JoinArea {
    /// Take the core's card: `None` while it is closed.
    pub fn show(&mut self, card: Option<&JoinVm>) {
        self.card = card.cloned();
    }

    /// Whether the card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// The address as typed.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// What the people who can let the account in are told, as typed.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }

    pub fn set_reason(&mut self, reason: String) {
        self.reason = reason;
    }

    /// Replace the address: typed, or a link's. What was typed for the last room's people goes.
    pub fn set_address(&mut self, address: String) {
        self.reason.clear();
        self.address = address;
    }

    /// The picture of the room shown, at avatar size.
    #[must_use]
    pub fn wanted_picture(&self) -> Option<Wanted> {
        let key = self.card.as_ref()?.room.as_ref()?.avatar.as_ref()?;
        Some((MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
    }

    /// The card, or `None` while it is closed.
    #[must_use]
    pub fn card(&self, pictures: &Pictures) -> Option<Element<'_, Message>> {
        let card = self.card.as_ref()?;
        let mut lines = Column::<Element<'_, Message>>::new()
            .push(text(tr!("Join a room")).size(20).boxed())
            .push(text(tr!("Room address or link")).boxed())
            .push(
                row![
                    text_input("#name:example.org", &self.address)
                        .named(tr!("Room address or link"))
                        .id(ADDRESS_FIELD)
                        .on_input(|value| send(JoinMsg::Address(value)))
                        .on_submit(send(JoinMsg::LookUp)),
                    focusable_button(text(tr!("Look up")), send(JoinMsg::LookUp)),
                ]
                .spacing(8)
                .align_y(Center)
                .boxed(),
            )
            .spacing(10);
        if card.looking {
            lines = lines.push(text(tr!("Looking the room up…")).boxed());
        }
        if let Some(room) = &card.room {
            lines = lines.push(self.preview(room, pictures));
        }
        if let Some(failure) = card.failure {
            lines = lines.push(text(failure.to_string()).boxed());
        }
        if card.can_ask() {
            lines = lines.push(
                text_input(tr!("Why you want to join (optional)"), &self.reason)
                    .on_input(|value| send(JoinMsg::Reason(value)))
                    .on_submit(send(JoinMsg::Ask))
                    .boxed(),
            );
        }
        let mut buttons = Row::<Element<'_, Message>>::new().spacing(8);
        if card.joining {
            lines = lines.push(text(card.joining_line()).boxed());
        } else if card.can_join() {
            buttons = buttons.push(
                focusable_button(text(confirm_label(card)), send(JoinMsg::Confirm))
                    .style(look::primary)
                    .boxed(),
            );
        }
        if card.asking {
            lines = lines.push(text(tr!("Asking…")).boxed());
        } else if card.can_ask() {
            buttons = buttons.push(
                focusable_button(text(tr!("Ask to join")), send(JoinMsg::Ask))
                    .style(look::primary)
                    .boxed(),
            );
        } else if card.can_take_back() {
            buttons = buttons.push(
                focusable_button(text(tr!("Take back the request")), send(JoinMsg::TakeBack))
                    .style(look::secondary)
                    .boxed(),
            );
        }
        let buttons = buttons.push(focusable_button(text(tr!("Cancel")), send(JoinMsg::Cancel)).boxed());
        Some(
            container(lines.push(buttons.boxed()))
                .padding(16)
                .width(Fit.max(460))
                .style(container::bordered_box)
                .boxed(),
        )
    }

    fn preview<'a>(&'a self, room: &'a RoomPreview, pictures: &Pictures) -> Element<'a, Message> {
        let picture = self
            .wanted_picture()
            .and_then(|(key, size)| pictures.get(&key, size));
        let quiet = |line: String| {
            text(line)
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .boxed()
        };
        let mut about = column![
            text(room.name.to_string()).size(look::size::TITLE),
            quiet(people(room)),
        ]
        .spacing(4)
        .width(Fill);
        if let Some(topic) = &room.topic {
            about = about.push(text(topic.to_string()).size(look::size::BODY).boxed());
        }
        if let Some(line) = entry_line(room) {
            about = about.push(quiet(line.to_owned()));
        }
        row![
            disc(room.room.as_str(), &room.name, picture, PICTURE),
            about
        ]
        .spacing(12)
        .boxed()
    }
}

fn people(room: &RoomPreview) -> String {
    if room.space {
        trn!(room.people, "Space, 1 person", "Space, {n} people")
    } else {
        trn!(room.people, "Room, 1 person", "Room, {n} people")
    }
}

fn entry_line(room: &RoomPreview) -> Option<&'static str> {
    if room.joined {
        return Some(tr!("You are already in it."));
    }
    match (room.requests, room.entry) {
        (Requests::Sent, _) => {
            Some(tr!("You asked to join. If you are let in, an invite shows in your room list."))
        }
        (Requests::Open, Entry::Members) => {
            Some(tr!("Members of certain rooms or spaces can join it. Others can ask to."))
        }
        (Requests::Open, _) => Some(tr!("You can ask to join it. Somebody in it has to let you in.")),
        (Requests::Closed, entry) => match entry {
            Entry::InviteOnly => Some(tr!("You need an invite to join it.")),
            Entry::Members => Some(tr!("Only members of certain rooms or spaces can join it.")),
            Entry::Open | Entry::Unknown => None,
        },
    }
}

fn confirm_label(card: &JoinVm) -> &'static str {
    match (&card.room, card.failure) {
        (Some(room), _) if room.joined => tr!("Open"),
        (None, Some(JoinFailure::NotFound | JoinFailure::LookupFailed)) => tr!("Join anyway"),
        _ => tr!("Join"),
    }
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use iced_test::simulator;

    use super::*;

    fn room() -> RoomPreview {
        RoomPreview {
            room: RoomId::new("!games:example.org"),
            name: Arc::from("Games"),
            topic: Some(Arc::from("Friday night")),
            avatar: None,
            people: 12,
            space: false,
            entry: Entry::Open,
            requests: Requests::Closed,
            joined: false,
        }
    }

    fn found(room: RoomPreview) -> JoinVm {
        JoinVm {
            room: Some(room),
            ..JoinVm::default()
        }
    }

    fn shows(card: &JoinVm, words: &str) -> bool {
        let mut area = JoinArea::default();
        area.show(Some(card));
        let view = area
            .card(&Pictures::default())
            .unwrap_or_else(|| panic!("no card is drawn"));
        simulator(view).find(words).is_ok()
    }

    #[test]
    fn a_found_room_says_what_it_is_and_offers_join() {
        for words in ["Games", "Friday night", "Room, 12 people", "Join", "Cancel"] {
            assert!(
                shows(&found(room()), words),
                "the card does not show {words:?}"
            );
        }
    }

    #[test]
    fn a_room_that_needs_an_invite_says_so_and_offers_no_join() {
        let card = found(RoomPreview {
            entry: Entry::InviteOnly,
            ..room()
        });
        assert!(shows(&card, "You need an invite to join it."));
        assert!(!shows(&card, "Join"));
    }

    #[test]
    fn a_room_the_account_is_in_is_opened_not_joined() {
        let card = found(RoomPreview {
            joined: true,
            entry: Entry::InviteOnly,
            ..room()
        });
        assert!(shows(&card, "Open") && !shows(&card, "Join"));
    }

    #[test]
    fn a_room_no_server_shows_can_be_joined_anyway() {
        let card = JoinVm {
            failure: Some(JoinFailure::NotFound),
            ..JoinVm::default()
        };
        assert!(shows(&card, "Join anyway"));
        let bad = JoinVm {
            failure: Some(JoinFailure::BadAddress),
            ..JoinVm::default()
        };
        assert!(!shows(&bad, "Join anyway"));
    }
}

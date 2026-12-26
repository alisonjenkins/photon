//! The forward card: the message, a search over the rooms, and Send beside each.
//!
//! The area keeps only the text being typed. The core owns the rest
//! ([`photon_api::forward::ForwardApi`]); this area mirrors and draws it.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use iced::widget::text_input;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::forward::ForwardRoom;
use photon_api::forward::ForwardState;
use photon_api::forward::ForwardVm;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::room_list::disc;
use crate::shell::Message;

/// The search field, which takes focus when the card opens.
pub const SEARCH_FIELD: &str = "forward-search";

/// The card's title.
pub const TITLE: &str = "Forward message";

/// The line of a room that is not encrypted, when the message comes from one that is.
pub const NOT_ENCRYPTED: &str = "Not encrypted, unlike this room";

/// The line when the text typed finds no room.
pub const NO_ROOMS: &str = "No room has that name.";

/// How tall the list of rooms grows before it scrolls.
const LIST_HEIGHT: f32 = 360.0;

/// A room's picture across.
const PICTURE: f32 = 32.0;

/// What the forward card reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForwardMsg {
    /// Open the card for this message of the open room.
    Open(EventId),
    /// Text typed into the search.
    Query(String),
    /// Send the message to this room.
    Send(RoomId),
    /// A send ended; the core has published how.
    Ended,
    Close,
}

/// The forward card as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct ForwardArea {
    card: Option<ForwardVm>,
    query: String,
}

const fn send(message: ForwardMsg) -> Message {
    Message::Forward(message)
}

impl ForwardArea {
    /// Take the core's card: `None` while it is closed.
    pub fn show(&mut self, card: Option<&ForwardVm>) {
        self.card = card.cloned();
    }

    /// Whether the card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// Replace the text typed.
    pub fn set_query(&mut self, query: String) {
        self.query = query;
    }

    /// The rooms' pictures, at avatar size.
    #[must_use]
    pub fn wanted_pictures(&self) -> Vec<Wanted> {
        self.card
            .iter()
            .flat_map(|card| card.rooms.iter())
            .filter_map(|room| room.avatar.as_ref())
            .map(|key| (MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
            .collect()
    }

    /// The card, or `None` while it is closed.
    #[must_use]
    pub fn card(&self, pictures: &Pictures) -> Option<Element<'_, Message>> {
        let card = self.card.as_ref()?;
        let mut rooms = Column::<Element<'_, Message>>::new().spacing(4).width(Fill);
        for room in card.rooms.iter() {
            rooms = rooms.push(room_row(room, pictures));
        }
        if card.rooms.is_empty() {
            rooms = rooms.push(text(tr(NO_ROOMS)).style(look::quiet_text).boxed());
        }
        let lines = column![
            text(tr(TITLE)).size(20),
            text(card.preview.to_string())
                .size(look::size::BODY)
                .style(look::quiet_text),
            text_input(tr!("Find a room"), &self.query)
                .id(SEARCH_FIELD)
                .on_input(|value| send(ForwardMsg::Query(value))),
            scrollable(rooms).height(Fit.max(LIST_HEIGHT)),
            focusable_button(text(tr!("Done")), send(ForwardMsg::Close)),
        ]
        .spacing(10);
        Some(
            container(lines)
                .padding(16)
                .width(Fit.max(460))
                .style(container::bordered_box)
                .boxed(),
        )
    }
}

fn room_row<'a>(room: &'a ForwardRoom, pictures: &Pictures) -> Element<'a, Message> {
    let picture = room
        .avatar
        .as_ref()
        .and_then(|key| pictures.get(&MediaKey::new(Arc::clone(key)), PictureSize::Avatar));
    let quiet = |line: String| text(line).size(look::size::SMALL).style(look::quiet_text);
    let mut about = column![text(room.name.to_string()).size(look::size::BODY)]
        .spacing(2)
        .width(Fill);
    if let Some(space) = &room.space {
        about = about.push(quiet(space.to_string()).boxed());
    }
    if room.loses_encryption {
        about = about.push(quiet(tr(NOT_ENCRYPTED).to_owned()).boxed());
    }
    let ask = |label| {
        focusable_button(text(label), send(ForwardMsg::Send(room.room.clone())))
            .style(look::secondary)
            .boxed()
    };
    let end: Element<'_, Message> = match room.state {
        ForwardState::NotAsked => ask(tr!("Send")),
        ForwardState::Sending => quiet("Sending…".to_owned()).boxed(),
        ForwardState::Sent => quiet(tr!("Sent").to_owned()).boxed(),
        ForwardState::Failed => row![
            text(tr!("Not sent")).size(look::size::SMALL).style(text::danger),
            ask(tr!("Try again"))
        ]
        .spacing(8)
        .align_y(Center)
        .boxed(),
    };
    row![
        disc(room.room.as_str(), &room.name, picture, PICTURE),
        about,
        end,
    ]
    .spacing(10)
    .align_y(Center)
    .boxed()
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use iced_test::simulator;

    use super::*;

    fn card(state: ForwardState, loses_encryption: bool) -> ForwardVm {
        ForwardVm {
            event: EventId::new("$e"),
            preview: Arc::from("lunch?"),
            rooms: Arc::from([ForwardRoom {
                room: RoomId::new("!games:example.org"),
                name: Arc::from("Games"),
                avatar: None,
                space: Some(Arc::from("Club")),
                loses_encryption,
                state,
            }]),
        }
    }

    fn shows(card: &ForwardVm, words: &str) -> bool {
        let mut area = ForwardArea::default();
        area.show(Some(card));
        let view = area
            .card(&Pictures::default())
            .unwrap_or_else(|| panic!("no card is drawn"));
        simulator(view).find(words).is_ok()
    }

    #[test]
    fn each_room_says_how_its_send_stands() {
        for (state, words) in [
            (ForwardState::NotAsked, "Send"),
            (ForwardState::Sending, "Sending…"),
            (ForwardState::Sent, "Sent"),
            (ForwardState::Failed, "Try again"),
        ] {
            assert!(shows(&card(state, false), words), "no {words:?}");
        }
        assert!(!shows(&card(ForwardState::Sent, false), "Send"));
    }

    #[test]
    fn a_room_that_would_lose_the_encryption_says_so() {
        assert!(shows(&card(ForwardState::NotAsked, true), NOT_ENCRYPTED));
        assert!(!shows(&card(ForwardState::NotAsked, false), NOT_ENCRYPTED));
    }

    #[test]
    fn a_search_that_finds_nothing_says_so() {
        let none = ForwardVm {
            rooms: Arc::from([]),
            ..card(ForwardState::NotAsked, false)
        };
        assert!(shows(&none, NO_ROOMS));
    }
}

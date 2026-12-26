//! The explore card (spec 021 T046): the homeserver's public rooms, to search and join.
//!
//! The area keeps only the text being typed; the core owns the list
//! ([`photon_api::explore::ExploreApi`]).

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
use photon_api::RoomId;
use photon_api::explore::ExploreVm;
use photon_api::explore::ListedRoom;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::join::JoinMsg;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::room_list::disc;
use crate::shell::Message;

/// The search field, which takes focus when the card opens.
pub const SEARCH_FIELD: &str = "explore-search";

const PICTURE: f32 = 36.0;
const LIST_HEIGHT: f32 = 420.0;

/// What the explore card reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExploreMsg {
    /// Open the card on every public room.
    Open,
    /// Open the card on the rooms of a space.
    Space(RoomId),
    /// Text typed into the search.
    Query(String),
    /// Search for the text typed: the button, or Enter in the field.
    Search,
    /// The next page, or the one that failed again.
    More,
    /// Join every room listed.
    JoinAll,
    /// A page ended, or joining the rooms did; the core has published it.
    Loaded,
    Close,
}

/// The explore card as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct ExploreArea {
    list: Option<ExploreVm>,
    query: String,
}

const fn send(message: ExploreMsg) -> Message {
    Message::Explore(message)
}

impl ExploreArea {
    /// Take the core's list: `None` while it is closed.
    pub fn show(&mut self, list: Option<&ExploreVm>) {
        self.list = list.cloned();
    }

    /// Whether the card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.list.is_some()
    }

    /// The search as typed.
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Replace the search text.
    pub fn set_query(&mut self, query: String) {
        self.query = query;
    }

    /// The pictures of the rooms listed, at avatar size.
    #[must_use]
    pub fn wanted_pictures(&self) -> Vec<Wanted> {
        self.list
            .iter()
            .flat_map(|list| list.rooms.iter())
            .filter_map(|room| room.avatar.as_ref())
            .map(|key| (MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
            .collect()
    }

    /// The search over the public rooms; a space's rooms are few enough to read through.
    fn search_row(&self) -> Element<'_, Message> {
        row![
            text_input(tr!("Search by name or topic"), &self.query)
                .id(SEARCH_FIELD)
                .on_input(|value| send(ExploreMsg::Query(value)))
                .on_submit(send(ExploreMsg::Search)),
            focusable_button(text(tr!("Search")), send(ExploreMsg::Search)),
        ]
        .spacing(8)
        .align_y(Center)
        .boxed()
    }

    /// The card, or `None` while it is closed.
    #[must_use]
    pub fn card(&self, pictures: &Pictures) -> Option<Element<'_, Message>> {
        let list = self.list.as_ref()?;
        let mut rooms = Column::<Element<'_, Message>>::new().spacing(4).width(Fill);
        for room in list.rooms.iter() {
            rooms = rooms.push(room_row(room, pictures));
        }
        if let Some(line) = list.status() {
            rooms = rooms.push(text(line).style(look::quiet_text).boxed());
        }
        if !list.loading && (list.more || list.failed) {
            let label = if list.failed {
                tr!("Try again")
            } else {
                tr!("More rooms")
            };
            rooms = rooms.push(focusable_button(text(label), send(ExploreMsg::More)).boxed());
        }
        let heading = list
            .space
            .as_ref()
            .map_or_else(|| tr!("Public rooms").to_owned(), |space| tr!("Rooms in {space}", space = space));
        let card = column![text(heading).size(20)]
            .extend(list.space.is_none().then(|| self.search_row()))
            .push(scrollable(rooms).height(Fit.max(LIST_HEIGHT)).boxed())
            .extend(list.join_line().map(|line| text(line).style(look::quiet_text).boxed()))
            .push(foot(list))
            .spacing(10);
        Some(
            container(card)
                .padding(16)
                .width(Fit.max(560))
                .style(container::bordered_box)
                .boxed(),
        )
    }
}

/// Close, and joining every room of a space beside it when there is more than one.
fn foot<'a>(list: &ExploreVm) -> Element<'a, Message> {
    let close = focusable_button(text(tr!("Close")), send(ExploreMsg::Close));
    let rooms = list.joinable();
    if rooms < 2 {
        return close.boxed();
    }
    let join = focusable_button(
        text(tr!("Join these {rooms} rooms", rooms = rooms)),
        send(ExploreMsg::JoinAll),
    )
    .style(look::secondary);
    row![close, join].spacing(8).boxed()
}

fn room_row<'a>(room: &'a ListedRoom, pictures: &Pictures) -> Element<'a, Message> {
    let picture = room
        .avatar
        .as_ref()
        .and_then(|key| pictures.get(&MediaKey::new(Arc::clone(key)), PictureSize::Avatar));
    let quiet = |line: String| {
        text(line)
            .size(look::size::SMALL)
            .style(look::quiet_text)
            .boxed()
    };
    let mut about = column![
        text(room.name.to_string()).size(look::size::BODY),
        quiet(room.people_line()),
    ]
    .spacing(2)
    .width(Fill);
    if let Some(topic) = &room.topic {
        about = about.push(quiet(first_line(topic)));
    }
    let (label, message) = if room.joined {
        (tr!("Open"), Message::OpenRoom(room.room.clone()))
    } else {
        (
            tr!("View"),
            Message::Join(JoinMsg::Link(Arc::clone(&room.address))),
        )
    };
    row![
        disc(room.room.as_str(), &room.name, picture, PICTURE),
        about,
        focusable_button(text(label), message).style(look::secondary),
    ]
    .spacing(10)
    .align_y(Center)
    .boxed()
}

/// A topic's first line, cut short: a directory's topics can be pages long, and the join card
/// shows the whole one.
fn first_line(topic: &str) -> String {
    const MOST: usize = 120;
    let line = topic.trim().lines().next().unwrap_or_default();
    if line.chars().count() <= MOST {
        return line.to_owned();
    }
    line.chars().take(MOST).chain(['…']).collect()
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use iced_test::simulator;

    use super::*;

    fn listed(joined: bool) -> ExploreVm {
        ExploreVm {
            rooms: Arc::from([ListedRoom {
                room: RoomId::new("!games:example.org"),
                name: Arc::from("Games"),
                topic: Some(Arc::from("Friday night\nand more")),
                avatar: None,
                people: 12,
                address: Arc::from("#games:example.org"),
                joined,
            }]),
            ..ExploreVm::default()
        }
    }

    fn press(list: &ExploreVm, label: &str) -> Vec<Message> {
        let mut area = ExploreArea::default();
        area.show(Some(list));
        let view = area
            .card(&Pictures::default())
            .unwrap_or_else(|| panic!("no card is drawn"));
        let mut ui = simulator(view);
        let _ = ui.click(label);
        ui.into_messages().collect()
    }

    #[test]
    fn a_room_elsewhere_is_viewed_and_one_already_joined_is_opened() {
        assert_eq!(
            press(&listed(false), "View"),
            [Message::Join(JoinMsg::Link(Arc::from(
                "#games:example.org"
            )))]
        );
        assert_eq!(
            press(&listed(true), "Open"),
            [Message::OpenRoom(RoomId::new("!games:example.org"))]
        );
    }

    #[test]
    fn more_is_offered_only_when_there_is_more_and_none_is_on_its_way() {
        let more = ExploreVm {
            more: true,
            ..listed(false)
        };
        assert_eq!(press(&more, "More rooms"), [send(ExploreMsg::More)]);
        let loading = ExploreVm {
            loading: true,
            ..more
        };
        assert!(press(&loading, "More rooms").is_empty());
        let failed = ExploreVm {
            failed: true,
            ..listed(false)
        };
        assert_eq!(press(&failed, "Try again"), [send(ExploreMsg::More)]);
    }

    #[test]
    fn a_long_topic_is_cut_to_a_line() {
        assert_eq!(first_line("one\ntwo"), "one");
        assert_eq!(first_line(&"é".repeat(200)).chars().count(), 121);
    }
}

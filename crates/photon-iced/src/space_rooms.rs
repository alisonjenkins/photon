//! The rooms of a space, in its settings: adding, removing and moving them (spec 021 R12).
//!
//! The area keeps only the text being typed and what it finds; the core owns the list
//! ([`photon_api::space_rooms::SpaceRoomsApi`]).

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::container;
use iced::widget::Row;
use iced::widget::text;
use iced::widget::tooltip;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::space_rooms::SpaceChange;
use photon_api::space_rooms::SpaceRoom;
use photon_api::space_rooms::SpaceRoomsVm;
use photon_text::tr;
use std::sync::Arc;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::icons::tinted;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::room_list::disc;
use crate::shell::Message;

/// The search for a room to add, which takes focus when it opens.
pub const ADD_FIELD: &str = "space-rooms-add";

/// A room's picture across.
const PICTURE: f32 = 24.0;

/// How many rooms the search lists; typing more narrows it.
const MOST_FOUND: usize = 8;

/// What the list of a space's rooms reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpaceRoomsMsg {
    /// A read or a change ended; the core has published it.
    Ended,
    /// Open the search for a room to add, or close it.
    Add,
    /// Text typed into that search.
    Query(String),
    Change(SpaceChange),
}

const fn send(message: SpaceRoomsMsg) -> Message {
    Message::SpaceRooms(message)
}

/// The rooms of a space as the iced GUI draws them.
#[derive(Debug, Default)]
pub struct SpaceRoomsArea {
    list: Option<SpaceRoomsVm>,
    /// The search for a room to add, while it is open.
    query: Option<String>,
    found: Vec<SpaceRoom>,
}

impl SpaceRoomsArea {
    /// Take the core's list: `None` while it is closed.
    pub fn show(&mut self, list: Option<&SpaceRoomsVm>) {
        let space = |list: Option<&SpaceRoomsVm>| list.map(|list| list.space.clone());
        if space(list) != space(self.list.as_ref()) {
            self.query = None;
        }
        self.list = list.cloned();
    }

    /// The search as typed, while it is open.
    #[must_use]
    pub fn query(&self) -> Option<&str> {
        self.query.as_deref()
    }

    /// Open the search with this in it, or close it.
    pub fn set_query(&mut self, query: Option<String>) {
        self.query = query;
    }

    /// Take the rooms the search finds.
    pub fn show_found(&mut self, found: Vec<SpaceRoom>) {
        self.found = found;
    }

    fn listed(&self) -> impl Iterator<Item = &SpaceRoom> {
        self.found.iter().take(MOST_FOUND)
    }

    /// The pictures of the rooms shown, at avatar size.
    pub fn wanted_pictures(&self) -> impl Iterator<Item = Wanted> + '_ {
        let held = self.list.iter().flat_map(|list| list.rooms.iter());
        let found = self.query.iter().flat_map(|_| self.listed());
        held.chain(found)
            .filter_map(|room| room.avatar.as_ref())
            .map(|key| (MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
    }

    /// The list, and the search under it for an account that may change the space.
    #[must_use]
    pub fn lines(&self, pictures: &Pictures) -> Vec<Element<'_, Message>> {
        let Some(list) = &self.list else {
            return Vec::new();
        };
        let mut lines = vec![words(tr!("Rooms, in the order the space lists them"))];
        if list.loading {
            lines.push(words(tr!("Loading the rooms…")));
        } else if list.failed {
            lines.push(words(tr!("The rooms could not be loaded.")));
        } else if list.rooms.is_empty() {
            lines.push(words(tr!("There are no rooms in this space yet.")));
        }
        let may = list.may_change && !list.saving;
        let bottom = list.rooms.len().saturating_sub(1);
        lines.extend(list.rooms.iter().enumerate().map(|(at, room)| {
            let moves = [
                (at > 0).then(|| (Icon::ChevronUp, tr!("Move up"), SpaceChange::Up(room.room.clone()))),
                (at < bottom)
                    .then(|| (Icon::ChevronDown, tr!("Move down"), SpaceChange::Down(room.room.clone()))),
            ];
            let mut line = about(room, pictures);
            if may {
                line = line
                    .extend(moves.into_iter().map(move_button))
                    .push(small(tr!("Remove"), SpaceRoomsMsg::Change(SpaceChange::Remove(room.room.clone()))));
            }
            line.boxed()
        }));
        if list.saving {
            lines.push(words(tr!("Saving…")));
        } else if list.save_failed {
            lines.push(words(tr!("The change could not be saved. The log has details.")));
        }
        if list.may_change {
            lines.extend(self.add_lines(may, pictures));
        }
        lines
    }

    fn add_lines(&self, may: bool, pictures: &Pictures) -> Vec<Element<'_, Message>> {
        let label = if self.query.is_some() {
            tr!("Done adding")
        } else {
            tr!("Add a room")
        };
        let mut lines = vec![
            focusable_button(text(label).size(look::size::BODY), send(SpaceRoomsMsg::Add))
                .style(look::secondary)
                .boxed(),
        ];
        let Some(query) = &self.query else {
            return lines;
        };
        lines.push(
            text_input(tr!("Search the rooms you are in"), query)
                .id(ADD_FIELD)
                .on_input(|query| send(SpaceRoomsMsg::Query(query)))
                .boxed(),
        );
        if self.found.is_empty() {
            lines.push(words(tr!("No other room you are in matches.")));
        }
        lines.extend(self.listed().map(|room| {
            let add = SpaceRoomsMsg::Change(SpaceChange::Add(room.room.clone()));
            let mut line = about(room, pictures);
            if may {
                line = line.push(small(tr!("Add"), add));
            }
            line.boxed()
        }));
        if self.found.len() > MOST_FOUND {
            lines.push(words(tr!("Type more of the name to find other rooms.")));
        }
        lines
    }
}

fn words(words: &'static str) -> Element<'static, Message> {
    text(words)
        .size(look::size::SMALL)
        .style(look::quiet_text)
        .width(Fill)
        .boxed()
}

fn about<'a>(room: &'a SpaceRoom, pictures: &Pictures) -> Row<Element<'a, Message>> {
    let picture = room
        .avatar
        .as_ref()
        .and_then(|key| pictures.get(&MediaKey::new(Arc::clone(key)), PictureSize::Avatar));
    Row::new()
        .push(disc(room.room.as_str(), &room.name, picture, PICTURE))
        .push(
            text(room.name.to_string())
                .size(look::size::BODY)
                .width(Fill)
                .boxed(),
        )
        .spacing(6)
        .align_y(Center)
}

/// One of a room's moves, or its empty place, so the buttons of all rows line up.
fn move_button<'a>(
    button: Option<(Icon, &'static str, SpaceChange)>,
) -> Element<'a, Message> {
    const ACROSS: f32 = 14.0;
    const PADDING: f32 = 5.0;
    let Some((shape, label, change)) = button else {
        return iced::widget::Space::new()
            .width(2.0f32.mul_add(PADDING, ACROSS))
            .boxed();
    };
    let press = focusable_button(
        tinted(shape, ACROSS, look::quiet),
        send(SpaceRoomsMsg::Change(change)),
    )
    .named(label)
    .padding(PADDING)
    .style(look::ghost);
    let words = container(text(label).size(look::size::SMALL))
        .padding([4, 8])
        .style(look::raised);
    tooltip(press, words).position(tooltip::Position::Top).boxed()
}

fn small<'a>(label: &'static str, message: SpaceRoomsMsg) -> Element<'a, Message> {
    focusable_button(text(label).size(look::size::SMALL), send(message))
        .style(look::ghost)
        .boxed()
}

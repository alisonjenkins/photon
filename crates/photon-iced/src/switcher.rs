//! The room switcher: a card that finds a room or a person by typing part of their name.
//!
//! The keymap's switcher shortcut (Ctrl+K) opens it from anywhere, a call included, with its
//! field focused.
//!
//! Up and Down move the highlight; Enter opens the highlighted room, as a click or Tab and
//! Enter on its row does; Escape closes the card. People with no chat yet are listed under the
//! rooms; picking one starts a chat, and the card stays until it is there or says why not. The
//! rows, their order and the row to start on come from the core (`NavigationApi::switcher`);
//! the text and the highlight are this GUI's.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::event::Status;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use iced::widget::text_input;
use iced::window;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::navigation::SwitcherRow;
use photon_api::navigation::SwitcherVm;
use photon_api::people::FoundPerson;
use photon_api::rooms::Activity;
use photon_text::tr;

use crate::cards::CardsMsg;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::room_list::disc;
use crate::shell::Message;

/// The field the card opens on.
pub const SEARCH_ID: &str = "switcher-search";
/// The rows, for scrolling to the highlighted one.
pub const LIST_ID: &str = "switcher-rows";

const TITLE: &str = "Go to a room or person";
const HINT: &str = "Type a name";
const NO_MATCHES: &str = "No room or chat has that name.";
/// Over the people with no chat yet.
const PEOPLE: &str = "Start a chat with";
/// Before the address of a room to look up.
const LOOK_UP: &str = "Look up a room";
const STARTING: &str = "Starting the chat…";

/// A row's height and the gap under it.
const ROW_HEIGHT: u16 = 34;
const ROW_GAP: u16 = 2;
/// The list keeps this height however many rows match, so the field stays put while typing.
const LIST_HEIGHT: u16 = 360;
const WIDTH: f32 = 480.0;

/// A move of the highlight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    First,
    Last,
}

/// What the switcher reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitcherMsg {
    /// Open the card, or leave it open.
    Open,
    Move(Move),
    /// Open the highlighted room, or start a chat with the highlighted person.
    Enter,
    /// Open this room: a click, or Tab and Enter, on its row.
    Pick(RoomId),
    /// Look up the room at the address typed: a click, or Tab and Enter, on its row.
    PickAddress,
    /// Start a chat with this person: a click, or Tab and Enter, on their row.
    PickPerson(UserId),
    /// The search field now holds this.
    Query(String),
}

/// What the shell does for the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitcherRequest {
    /// Open this room; the card has closed.
    Open(RoomId),
    /// Look up the room at this address; the card has closed.
    LookUp(String),
    /// Start a chat with this person, or open the one there is. The card stays open for how it
    /// goes.
    StartChat(UserId),
    /// List what the field's new text finds, and hand it to [`SwitcherArea::found`].
    Search,
    /// Scroll the list to the highlight, this far down.
    Scroll(u16),
}

/// What a row leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Room(RoomId),
    Person(UserId),
    /// The room at the address typed.
    Address,
}

/// The row of `listed` at `at`, counting the people on from the rooms, and the address last.
fn target_at(listed: &SwitcherVm, at: usize) -> Option<Target> {
    let rooms = listed.rows.iter().map(|row| Target::Room(row.room.clone()));
    let people = listed
        .people
        .iter()
        .map(|person| Target::Person(person.user.clone()));
    let address = listed.address.then_some(Target::Address);
    rooms.chain(people).chain(address).nth(at)
}

/// Where `target` is in `listed`, counted as [`target_at`] does.
fn place_of(listed: &SwitcherVm, target: &Target) -> Option<usize> {
    match target {
        Target::Room(room) => listed.rows.iter().position(|row| &row.room == room),
        Target::Person(user) => listed
            .people
            .iter()
            .position(|person| &person.user == user)
            .map(|at| listed.rows.len().saturating_add(at)),
        Target::Address => listed
            .address
            .then(|| listed.rows.len().saturating_add(listed.people.len())),
    }
}

/// The row the core starts on.
fn start(listed: &SwitcherVm) -> Option<usize> {
    let room = listed.first.clone().map(Target::Room);
    let person = || listed.first_person.clone().map(Target::Person);
    // Text that is an address is seldom anything else.
    let address = || listed.address.then_some(Target::Address);
    place_of(listed, &room.or_else(address).or_else(person)?)
}

/// The switcher card: closed, or open on the core's rows with one highlighted.
#[derive(Debug, Default)]
pub struct SwitcherArea {
    query: String,
    listed: Option<SwitcherVm>,
    highlighted: Option<usize>,
}

impl SwitcherArea {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.listed.is_some()
    }

    /// What is typed in the field.
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Open on `listed`, every room, with nothing typed.
    pub fn open(&mut self, listed: SwitcherVm) {
        self.query.clear();
        self.found(listed);
    }

    /// Show what the text just typed finds, highlighting the row the core starts on.
    pub fn found(&mut self, listed: SwitcherVm) {
        self.highlighted = start(&listed);
        self.listed = Some(listed);
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    /// Take the core's rows again while open, keeping the highlight on the same row. When that
    /// row has gone it moves to the row the core starts on or the first room, never to a guess at
    /// a person.
    pub fn refresh(&mut self, listed: SwitcherVm) {
        let Some(old) = &self.listed else {
            return;
        };
        if *old == listed {
            return;
        }
        self.highlighted = self
            .highlighted()
            .and_then(|target| place_of(&listed, &target))
            .or_else(|| start(&listed))
            .or_else(|| (!listed.rows.is_empty()).then_some(0));
        self.listed = Some(listed);
    }

    /// The highlighted room or person.
    #[must_use]
    pub fn highlighted(&self) -> Option<Target> {
        target_at(self.listed.as_ref()?, self.highlighted?)
    }

    /// How far down the list to scroll so the highlighted row is in the middle of it.
    #[must_use]
    pub fn scroll(&self) -> Option<u16> {
        const ROW: u16 = ROW_HEIGHT + ROW_GAP;
        const MIDDLE: u16 = (LIST_HEIGHT - ROW_HEIGHT) / 2;
        let at = self.highlighted?;
        // The people have a heading over them, as tall as a row.
        let listed = self.listed.as_ref()?;
        let heading = usize::from(at >= listed.rows.len() && !listed.people.is_empty());
        let above = u16::try_from(at.saturating_add(heading)).ok()?;
        Some(above.saturating_mul(ROW).saturating_sub(MIDDLE))
    }

    /// React to `message`; what the shell must do for it, if anything. A closed card reacts to
    /// nothing. Picking a room closes the card.
    pub fn update(&mut self, message: SwitcherMsg) -> Option<SwitcherRequest> {
        let listed = self.listed.as_ref()?;
        let len = listed
            .rows
            .len()
            .saturating_add(listed.people.len())
            .saturating_add(usize::from(listed.address));
        let target = match message {
            SwitcherMsg::Open => None,
            SwitcherMsg::Move(step) => {
                self.highlighted = moved(len, self.highlighted, step);
                return self.scroll().map(SwitcherRequest::Scroll);
            }
            SwitcherMsg::Enter => self.highlighted(),
            SwitcherMsg::Pick(room) => Some(Target::Room(room)),
            SwitcherMsg::PickAddress => Some(Target::Address),
            SwitcherMsg::PickPerson(user) => Some(Target::Person(user)),
            SwitcherMsg::Query(query) => {
                self.query = query;
                return Some(SwitcherRequest::Search);
            }
        }?;
        Some(match target {
            Target::Room(room) => {
                self.close();
                SwitcherRequest::Open(room)
            }
            Target::Person(user) => SwitcherRequest::StartChat(user),
            Target::Address => {
                let address = std::mem::take(&mut self.query);
                self.close();
                SwitcherRequest::LookUp(address)
            }
        })
    }

    /// The pictures of the rooms and people listed.
    pub fn wanted_pictures(&self) -> impl Iterator<Item = Wanted> + '_ {
        self.listed
            .iter()
            .flat_map(|listed| {
                let rooms = listed.rows.iter().map(|row| row.avatar.as_ref());
                rooms.chain(listed.people.iter().map(|person| person.avatar.as_ref()))
            })
            .filter_map(picture_key)
            .map(|key| (key, PictureSize::Avatar))
    }

    /// The card, while open, with each room's and person's picture from `pictures` once it has
    /// loaded, and how `starting` a chat with the person picked goes.
    #[must_use]
    pub fn card<'a>(
        &'a self,
        starting: &Activity,
        pictures: &'a Pictures,
    ) -> Option<Element<'a, Message>> {
        let listed = self.listed.as_ref()?;
        let field = text_input(tr(HINT), &self.query)
            .id(SEARCH_ID)
            .style(look::field)
            .on_input(|query| Message::Switcher(SwitcherMsg::Query(query)))
            .on_submit(Message::Switcher(SwitcherMsg::Enter));
        let mut rows = column![].spacing(f32::from(ROW_GAP));
        for (at, row) in listed.rows.iter().enumerate() {
            rows = rows.push(room_row(row, self.highlighted == Some(at), pictures));
        }
        if !listed.people.is_empty() {
            rows = rows.push(heading());
        }
        for (at, person) in (listed.rows.len()..).zip(&listed.people) {
            rows = rows.push(person_row(person, self.highlighted == Some(at), pictures));
        }
        if listed.address {
            let at = listed.rows.len().saturating_add(listed.people.len());
            rows = rows.push(address_row(&self.query, self.highlighted == Some(at)));
        }
        let nothing = listed.rows.is_empty() && listed.people.is_empty() && !listed.address;
        if let Some(note) = listed.note.or_else(|| nothing.then_some(tr(NO_MATCHES))) {
            rows = rows.push(
                text(note)
                    .size(look::size::BODY)
                    .style(look::quiet_text)
                    .boxed(),
            );
        }
        let foot = if starting.busy {
            text(tr(STARTING)).style(look::quiet_text)
        } else if let Some(failure) = &starting.failure {
            text(failure.to_string()).style(look::alarm_text)
        } else {
            text(tr!("Up and Down move, Enter opens, Escape closes. A call stays where it is."))
                .style(look::faint_text)
        };
        Some(
            column![
                text(tr(TITLE)).size(20),
                field,
                scrollable(rows)
                    .id(LIST_ID)
                    .width(Fill)
                    .height(f32::from(LIST_HEIGHT)),
                foot.size(look::size::SMALL),
            ]
            .spacing(10)
            .width(WIDTH)
            .boxed(),
        )
    }
}

fn picture_key(avatar: Option<&Arc<str>>) -> Option<MediaKey> {
    Some(MediaKey::new(Arc::clone(avatar?)))
}

/// The heading over the people.
fn heading<'a>() -> Element<'a, Message> {
    container(text(tr(PEOPLE)).size(look::size::SMALL).style(look::faint_text))
        .height(f32::from(ROW_HEIGHT))
        .padding([0, 10])
        .align_y(Center)
        .boxed()
}

/// A room's row: its picture and name, and the space it is in.
fn room_row<'a>(
    room: &'a SwitcherRow,
    highlighted: bool,
    pictures: &'a Pictures,
) -> Element<'a, Message> {
    list_row(
        disc(
            room.room.as_str(),
            &room.label,
            picture_key(room.avatar.as_ref())
                .and_then(|key| pictures.get(&key, PictureSize::Avatar)),
            look::space::LIST_AVATAR,
        ),
        &room.label,
        room.space.as_deref(),
        highlighted,
        SwitcherMsg::Pick(room.room.clone()),
    )
}

/// A person's row: their picture and name, and their user id, since two people can share a name.
fn person_row<'a>(
    person: &'a FoundPerson,
    highlighted: bool,
    pictures: &'a Pictures,
) -> Element<'a, Message> {
    let id = person.user.as_str();
    list_row(
        disc(
            id,
            &person.name,
            picture_key(person.avatar.as_ref())
                .and_then(|key| pictures.get(&key, PictureSize::Avatar)),
            look::space::LIST_AVATAR,
        ),
        &person.name,
        (*person.name != *id).then_some(id),
        highlighted,
        SwitcherMsg::PickPerson(person.user.clone()),
    )
}

/// The row for the room at the address typed.
fn address_row(address: &str, highlighted: bool) -> Element<'_, Message> {
    let line = row![
        text(tr(LOOK_UP)).size(look::size::BODY),
        text(address.trim())
            .size(look::size::SMALL)
            .style(look::faint_text)
            .wrapping(text::Wrapping::None),
    ]
    .spacing(10)
    .height(f32::from(ROW_HEIGHT))
    .align_y(Center);
    focusable_button(line, Message::Switcher(SwitcherMsg::PickAddress))
        .width(Fill)
        .padding([0, 10])
        .style(look::row(highlighted))
        .boxed()
}

fn list_row<'a>(
    disc: Element<'a, Message>,
    name: &'a str,
    beside: Option<&'a str>,
    highlighted: bool,
    picks: SwitcherMsg,
) -> Element<'a, Message> {
    let mut line = row![disc, text(name).size(look::size::BODY)]
        .spacing(10)
        .height(f32::from(ROW_HEIGHT))
        .align_y(Center);
    if let Some(beside) = beside {
        line = line.push(
            text(beside)
                .size(look::size::SMALL)
                .style(look::faint_text)
                .boxed(),
        );
    }
    focusable_button(line, Message::Switcher(picks))
        .width(Fill)
        .padding([0, 10])
        .style(look::row(highlighted))
        .boxed()
}

/// The highlight after `step` in a list of `len`: stops at either end; with none, Down starts
/// at the top and Up at the bottom.
fn moved(len: usize, from: Option<usize>, step: Move) -> Option<usize> {
    let last = len.checked_sub(1)?;
    Some(match (step, from) {
        (Move::First, _) | (Move::Down, None) => 0,
        (Move::Last, _) | (Move::Up, None) => last,
        (Move::Down, Some(at)) => at.saturating_add(1).min(last),
        (Move::Up, Some(at)) => at.saturating_sub(1),
    })
}

/// The switcher's keys with no modifier, as messages; the shell listens while the card is open.
///
/// The search field takes every key while it has focus, so Up, Down and Escape act whether it
/// took them or not: it has one line, and Escape in it should close the card at once. Home,
/// End and Enter act only when no widget took them.
#[must_use]
// listen_with hands the event by value.
#[allow(clippy::needless_pass_by_value)]
pub fn key(event: iced::Event, status: Status, _: window::Id) -> Option<Message> {
    use iced::keyboard::{Event, Key, key::Named};
    let iced::Event::Keyboard(Event::KeyPressed {
        key: Key::Named(named),
        modifiers,
        ..
    }) = event
    else {
        return None;
    };
    if !modifiers.is_empty() {
        return None;
    }
    let message = match (named, status) {
        (Named::ArrowUp, _) => SwitcherMsg::Move(Move::Up),
        (Named::ArrowDown, _) => SwitcherMsg::Move(Move::Down),
        // The window's own Escape closes the card when no widget took the key.
        (Named::Escape, Status::Captured) => return Some(Message::Cards(CardsMsg::Dismiss)),
        (Named::Home, Status::Ignored) => SwitcherMsg::Move(Move::First),
        (Named::End, Status::Ignored) => SwitcherMsg::Move(Move::Last),
        (Named::Enter, Status::Ignored) => SwitcherMsg::Enter,
        _ => return None,
    };
    Some(Message::Switcher(message))
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use iced_test::simulator;
    use photon_api::navigation::SwitcherRow;

    use super::*;

    fn listed(first: Option<&str>) -> SwitcherVm {
        let row = |id: &str, label: &str| SwitcherRow {
            room: RoomId::new(id),
            label: label.into(),
            avatar: None,
            space: None,
        };
        SwitcherVm {
            rows: vec![
                row("!a:x", "General"),
                row("!b:x", "Design  (in call)"),
                row("!c:x", "Ana"),
            ],
            first: first.map(RoomId::new),
            ..SwitcherVm::default()
        }
    }

    fn on(room: &str) -> Target {
        Target::Room(RoomId::new(room))
    }

    fn person(id: &str, name: &str) -> FoundPerson {
        FoundPerson {
            user: UserId::new(id),
            name: name.into(),
            avatar: None,
        }
    }

    #[test]
    fn people_follow_the_rooms_and_picking_one_keeps_the_card_open() {
        let bob = UserId::new("@bob:x");
        let mut area = SwitcherArea::default();
        area.open(SwitcherVm {
            people: vec![person("@bob:x", "Bob")],
            ..listed(Some("!c:x"))
        });
        assert_eq!(
            area.update(SwitcherMsg::Move(Move::Down)),
            Some(SwitcherRequest::Scroll(0))
        );
        assert_eq!(area.highlighted(), Some(Target::Person(bob.clone())));
        assert_eq!(
            area.update(SwitcherMsg::Enter),
            Some(SwitcherRequest::StartChat(bob.clone()))
        );
        assert!(area.is_open(), "it shows how starting the chat goes");

        let pictures = Pictures::default();
        let card = |starting: &Activity, words: &str| {
            let card = area.card(starting, &pictures).expect("the card is open");
            simulator(card).find(words).is_ok()
        };
        assert!(card(&Activity::default(), PEOPLE));
        assert!(card(&Activity::default(), "@bob:x"));
        let busy = Activity {
            busy: true,
            ..Activity::default()
        };
        assert!(card(&busy, STARTING));
        let failure = photon_api::rooms::RoomsFailure::NotSignedIn;
        let words = failure.to_string();
        let failed = Activity {
            failure: Some(failure),
            ..Activity::default()
        };
        assert!(card(&failed, &words));

        let view = area
            .card(&Activity::default(), &pictures)
            .expect("the card is open");
        let mut ui = simulator(view);
        let _ = ui.click("Bob");
        assert!(
            ui.into_messages()
                .any(|sent| sent == Message::Switcher(SwitcherMsg::PickPerson(bob.clone())))
        );
    }

    #[test]
    fn the_only_person_found_is_highlighted_when_they_arrive() {
        let mut area = SwitcherArea::default();
        area.open(SwitcherVm::default());
        assert_eq!(area.highlighted(), None);
        area.refresh(SwitcherVm {
            people: vec![person("@bob:x", "Bob")],
            first_person: Some(UserId::new("@bob:x")),
            ..SwitcherVm::default()
        });
        assert_eq!(
            area.highlighted(),
            Some(Target::Person(UserId::new("@bob:x")))
        );
    }

    #[test]
    fn people_arriving_with_no_clear_match_highlight_nobody() {
        let mut area = SwitcherArea::default();
        area.open(SwitcherVm::default());
        area.refresh(SwitcherVm {
            people: vec![person("@bob:x", "Bob"), person("@bo:x", "Bo")],
            ..SwitcherVm::default()
        });
        assert_eq!(area.highlighted(), None);
        assert_eq!(area.update(SwitcherMsg::Enter), None, "Enter guessed");
    }

    #[test]
    fn an_address_is_a_row_of_its_own_and_enter_looks_it_up() {
        let mut area = SwitcherArea::default();
        area.open(SwitcherVm::default());
        area.update(SwitcherMsg::Query("#new:x".to_owned()));
        area.found(SwitcherVm {
            people: vec![person("@bob:x", "Bob")],
            first_person: Some(UserId::new("@bob:x")),
            address: true,
            ..SwitcherVm::default()
        });
        assert_eq!(area.highlighted(), Some(Target::Address));
        area.update(SwitcherMsg::Move(Move::Up));
        assert_eq!(
            area.highlighted(),
            Some(Target::Person(UserId::new("@bob:x")))
        );
        area.update(SwitcherMsg::Move(Move::Last));
        assert_eq!(
            area.update(SwitcherMsg::Enter),
            Some(SwitcherRequest::LookUp("#new:x".to_owned()))
        );
        assert!(!area.is_open(), "the join card takes over");
    }

    fn opens(room: &str) -> SwitcherRequest {
        SwitcherRequest::Open(RoomId::new(room))
    }

    #[test]
    fn typing_asks_for_a_search_and_starts_on_its_first_row() {
        let mut area = SwitcherArea::default();
        area.open(listed(Some("!b:x")));
        assert_eq!(
            area.update(SwitcherMsg::Query("an".to_owned())),
            Some(SwitcherRequest::Search)
        );
        assert_eq!(area.query(), "an");
        area.found(listed(Some("!c:x")));
        assert_eq!(area.highlighted(), Some(on("!c:x")));
        area.close();
        assert_eq!(area.query(), "", "it opens empty the next time");
    }

    #[test]
    fn a_search_that_finds_nothing_says_so_and_enter_does_nothing() {
        let mut area = SwitcherArea::default();
        area.open(listed(None));
        area.update(SwitcherMsg::Query("zzz".to_owned()));
        area.found(SwitcherVm::default());
        assert_eq!(area.update(SwitcherMsg::Enter), None);
        assert!(area.is_open());
        let pictures = Pictures::default();
        let card = area
            .card(&Activity::default(), &pictures)
            .expect("the card is open");
        assert!(simulator(card).find(NO_MATCHES).is_ok());
    }

    #[test]
    fn moving_scrolls_the_highlight_to_the_middle_of_the_list() {
        let mut area = SwitcherArea::default();
        let row = listed(None).rows.remove(0);
        area.open(SwitcherVm {
            rows: vec![row; 30],
            ..SwitcherVm::default()
        });
        assert_eq!(area.scroll(), None, "nothing is highlighted");
        assert_eq!(
            area.update(SwitcherMsg::Move(Move::First)),
            Some(SwitcherRequest::Scroll(0))
        );
        assert_eq!(
            area.update(SwitcherMsg::Move(Move::Last)),
            Some(SwitcherRequest::Scroll(29 * 36 - 163))
        );
    }

    #[test]
    fn the_listed_rooms_pictures_are_wanted() {
        let mut area = SwitcherArea::default();
        let mut vm = listed(None);
        vm.rows[2].avatar = Some("mxc://x/ana".into());
        vm.rows[1].space = Some("Work".into());
        area.open(vm);
        let wanted: Vec<Wanted> = area.wanted_pictures().collect();
        assert_eq!(
            wanted,
            [(MediaKey::new("mxc://x/ana"), PictureSize::Avatar)]
        );
        let pictures = Pictures::default();
        let card = area
            .card(&Activity::default(), &pictures)
            .expect("the card is open");
        assert!(simulator(card).find("Work").is_ok(), "the space is named");
    }

    #[test]
    fn it_opens_on_the_cores_first_row() {
        let mut area = SwitcherArea::default();
        assert!(!area.is_open());
        assert!(
            area.card(&Activity::default(), &Pictures::default())
                .is_none()
        );
        area.open(listed(Some("!b:x")));
        assert!(area.is_open());
        assert_eq!(area.highlighted(), Some(on("!b:x")));
    }

    #[test]
    fn the_keys_move_the_highlight_and_stop_at_the_ends() {
        let mut area = SwitcherArea::default();
        area.open(listed(Some("!a:x")));
        area.update(SwitcherMsg::Move(Move::Up));
        assert_eq!(area.highlighted(), Some(on("!a:x")));
        area.update(SwitcherMsg::Move(Move::Down));
        assert_eq!(area.highlighted(), Some(on("!b:x")));
        area.update(SwitcherMsg::Move(Move::Last));
        area.update(SwitcherMsg::Move(Move::Down));
        assert_eq!(area.highlighted(), Some(on("!c:x")));
        area.update(SwitcherMsg::Move(Move::First));
        assert_eq!(area.highlighted(), Some(on("!a:x")));
    }

    #[test]
    fn with_no_highlight_down_starts_at_the_top_and_up_at_the_bottom() {
        assert_eq!(moved(3, None, Move::Down), Some(0));
        assert_eq!(moved(3, None, Move::Up), Some(2));
        assert_eq!(moved(0, None, Move::Down), None);
        assert_eq!(moved(3, Some(1), Move::Up), Some(0));
    }

    #[test]
    fn enter_opens_the_highlighted_room_and_closes_the_card() {
        let mut area = SwitcherArea::default();
        area.open(listed(Some("!b:x")));
        assert_eq!(area.update(SwitcherMsg::Enter), Some(opens("!b:x")));
        assert!(!area.is_open());
        assert_eq!(
            area.update(SwitcherMsg::Enter),
            None,
            "a closed card opens nothing"
        );
    }

    #[test]
    fn a_picked_row_opens_its_room() {
        let mut area = SwitcherArea::default();
        area.open(listed(None));
        assert_eq!(area.highlighted(), None);
        assert_eq!(
            area.update(SwitcherMsg::Pick(RoomId::new("!c:x"))),
            Some(opens("!c:x"))
        );
        assert!(!area.is_open());
    }

    #[test]
    fn new_rows_keep_the_highlight_on_its_room() {
        let mut area = SwitcherArea::default();
        area.refresh(listed(None));
        assert!(!area.is_open(), "refreshing a closed card opens it");
        area.open(listed(Some("!b:x")));
        let mut moved_rows = listed(None);
        moved_rows.rows.swap(0, 1);
        area.refresh(moved_rows);
        assert_eq!(area.highlighted(), Some(on("!b:x")));
        area.refresh(SwitcherVm {
            rows: listed(None).rows.into_iter().take(1).collect(),
            ..SwitcherVm::default()
        });
        assert_eq!(area.highlighted(), Some(on("!a:x")));
    }

    #[test]
    fn the_card_lists_each_rooms_label_and_a_click_picks_it() {
        let mut area = SwitcherArea::default();
        area.open(listed(None));
        let pictures = Pictures::default();
        let card = area
            .card(&Activity::default(), &pictures)
            .expect("the card is open");
        let mut ui = simulator(card);
        assert!(ui.find("Design  (in call)").is_ok());
        let _ = ui.click("Ana");
        assert!(
            ui.into_messages()
                .any(|m| m == Message::Switcher(SwitcherMsg::Pick(RoomId::new("!c:x"))))
        );
    }

    fn press(
        named: iced::keyboard::key::Named,
        modifiers: iced::keyboard::Modifiers,
    ) -> iced::Event {
        use iced::keyboard::{Event, Key, Location, key::NativeCode, key::Physical};
        iced::Event::Keyboard(Event::KeyPressed {
            key: Key::Named(named),
            modified_key: Key::Named(named),
            physical_key: Physical::Unidentified(NativeCode::Unidentified),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        })
    }

    #[test]
    fn only_plain_arrows_home_end_and_enter_are_switcher_keys() {
        use iced::keyboard::{Modifiers, key::Named};
        let sent = |named, modifiers| {
            key(
                press(named, modifiers),
                Status::Ignored,
                window::Id::unique(),
            )
        };
        for (named, message) in [
            (Named::ArrowUp, SwitcherMsg::Move(Move::Up)),
            (Named::ArrowDown, SwitcherMsg::Move(Move::Down)),
            (Named::Home, SwitcherMsg::Move(Move::First)),
            (Named::End, SwitcherMsg::Move(Move::Last)),
            (Named::Enter, SwitcherMsg::Enter),
        ] {
            assert_eq!(
                sent(named, Modifiers::empty()),
                Some(Message::Switcher(message)),
                "{named:?}"
            );
        }
        assert_eq!(sent(Named::ArrowDown, Modifiers::ALT), None);
        assert_eq!(sent(Named::Tab, Modifiers::empty()), None);
        assert_eq!(sent(Named::Escape, Modifiers::empty()), None);
    }

    #[test]
    fn the_field_keeps_home_end_and_enter_but_not_up_down_or_escape() {
        use iced::keyboard::{Modifiers, key::Named};
        let sent = |named| {
            key(
                press(named, Modifiers::empty()),
                Status::Captured,
                window::Id::unique(),
            )
        };
        assert_eq!(
            sent(Named::ArrowDown),
            Some(Message::Switcher(SwitcherMsg::Move(Move::Down)))
        );
        assert_eq!(
            sent(Named::ArrowUp),
            Some(Message::Switcher(SwitcherMsg::Move(Move::Up)))
        );
        assert_eq!(sent(Named::Escape), Some(Message::Cards(CardsMsg::Dismiss)));
        for kept in [Named::Home, Named::End, Named::Enter] {
            assert_eq!(sent(kept), None, "{kept:?}");
        }
    }
}

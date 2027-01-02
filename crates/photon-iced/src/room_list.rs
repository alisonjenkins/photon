//! The room list: one button per room, in the order the core gives, each with the room's
//! picture (its initial until the picture loads) and the pictures of who is in its call.

use iced::Widget as _;
use std::collections::HashMap;
use std::sync::Arc;

use iced::alignment::Vertical::Center;
use iced::widget::{Space, column, container, mouse_area, row, scrollable, text, tooltip};
use iced::{Background, Border, Color, Element, Fill, Font, Padding, Theme, font};
use photon_api::capabilities::{CanEditRoom, CanModerate};
use photon_api::frontend::RoomListView;
use photon_api::ids::RoomId;
use photon_api::kept_drafts::DraftedRooms;
use photon_api::keymap::KeymapVm;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::navigation::{NavVm, RailEntry, RailUnread, RoomSection, SectionVm};
use photon_api::parts::RoomRowParts;
use photon_api::mark_all_read::MarkAllReadVm;
use photon_api::direct_files::DirectFileVm;
use photon_api::removed::RemovedVm;
use photon_api::room_menu::RoomMenuVm;
use photon_api::room_menu::RoomTag;
use photon_api::rooms::{
    CallPerson, Membership, RoomKind, RoomOpenState, RoomRow, RoomsVm, UnreadBadge,
};
use photon_api::strings::MessageId;
use photon_text::{tr, tr_in};

use crate::dialogs;
use crate::dialogs::DialogsArea;
use crate::drag::Dragged;
use crate::drag::draggable;
use crate::fling::fling;
use crate::focusable_button::focusable_button;
use crate::friends;
use crate::friends::FriendsMsg;
use crate::icons;
use crate::icons::Icon;
use crate::media::Pictures;
use crate::media::Shown;
use crate::media::Wanted;
use crate::look;
use crate::media::disc_radius;
use crate::media::round_picture;
use crate::mentions::{disc_style, initial};
use crate::menu;
use crate::menu::Menu;
use crate::near_rows::NearRows;
use crate::near_rows::Row;
use crate::near_rows::Versions;
use crate::near_rows::key;
use crate::room_filter;
use crate::direct_files;
use crate::removed;
use crate::room_filter::FilterMsg;
use crate::room_info::RoomInfoMsg;
use crate::room_menu;
use crate::room_menu::OpenMenu;
use crate::room_menu::RoomCode;
use crate::room_menu::RoomMenuMsg;
use crate::past_calls::CALLS;
use crate::past_calls::PastCallsMsg;
use crate::saved::SAVED_MESSAGES;
use crate::saved::SavedMsg;
use crate::search::MENTIONS;
use crate::search::SearchMsg;
use crate::shell::Message;

/// The button that opens the settings of the space shown, for a test to press.
pub const SPACE_SETTINGS: &str = "room-list-space-settings";

/// What one row of the list is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    /// A heading: its section's index in the core's.
    Section(usize),
    /// A room: its index in the rows.
    Room(usize),
}

/// The room list as the iced GUI draws it: the rooms of the rail entry the core shows.
#[derive(Debug)]
pub struct RoomListArea {
    rows: Arc<[RoomRow]>,
    state: RoomsVm,
    nav: Arc<NavVm>,
    /// The rows the rail picks and the headings over them, in list order, each with the row as
    /// the list places it.
    visible: Vec<(Line, Row)>,
    /// Each of `rows` as the list places it, kept for when the rail picks others.
    placed: HashMap<RoomId, (Line, Row)>,
    counter: Versions,
    /// The menu open on one of the rows.
    menu: Option<OpenMenu>,
    /// What is dragged now, also when the list takes none of it.
    dragged: Option<Dragged>,
    /// The files handed straight to somebody.
    direct_files: Arc<[DirectFileVm]>,
    /// The rooms the user was removed from.
    removed: Vec<RemovedVm>,
    /// The menu of the filter is open.
    picking_filter: bool,
    /// The rooms with something written and not sent.
    drafted: Arc<DraftedRooms>,
    /// How marking every listed room read goes.
    marking: MarkAllReadVm,
    /// The shortcuts in force, for the tips of the buttons that have one.
    keys: KeymapVm,
    /// The core's on-screen text.
    text: fn(MessageId) -> &'static str,
}

impl RoomListView for RoomListArea {
    fn show_rooms(&mut self, rows: &Arc<[RoomRow]>, state: &RoomsVm) {
        self.state.clone_from(state);
        // Only the state moved, as when a room opens.
        if Arc::ptr_eq(&self.rows, rows) {
            return;
        }
        let versions = self
            .counter
            .update(&self.rows, rows, |row| key(&row.id), PartialEq::eq);
        self.placed = rows
            .iter()
            .zip(versions)
            .enumerate()
            .map(|(index, (row, version))| {
                let place = Row {
                    key: key(&row.id),
                    version,
                    gap: 2,
                };
                (row.id.clone(), (Line::Room(index), place))
            })
            .collect();
        self.rows = Arc::clone(rows);
        self.pick_visible();
    }
}

impl RoomListArea {
    /// A list that shows the core's text through `text`.
    #[must_use]
    pub fn new(text: fn(MessageId) -> &'static str) -> Self {
        Self {
            rows: Arc::from([]),
            state: RoomsVm::default(),
            nav: Arc::default(),
            visible: Vec::new(),
            placed: HashMap::new(),
            counter: Versions::default(),
            menu: None,
            dragged: None,
            direct_files: Arc::default(),
            removed: Vec::new(),
            picking_filter: false,
            drafted: Arc::default(),
            marking: MarkAllReadVm::default(),
            keys: KeymapVm::default(),
            text,
        }
    }

    /// Name the shortcuts of `keymap` in the tips of the buttons.
    pub fn show_keys(&mut self, keymap: &KeymapVm) {
        self.keys.clone_from(keymap);
    }

    /// Open or close the menu of the filter.
    pub const fn set_picking_filter(&mut self, open: bool) {
        self.picking_filter = open;
    }

    /// Take how marking every listed room read goes.
    pub fn show_marking(&mut self, marking: MarkAllReadVm) {
        self.marking = marking;
    }

    /// Whether the menu of the filter is open.
    #[must_use]
    pub const fn is_picking_filter(&self) -> bool {
        self.picking_filter
    }

    /// Mark the rooms that hold a draft.
    pub fn show_drafted(&mut self, drafted: Arc<DraftedRooms>) {
        self.drafted = drafted;
    }

    /// Whether `room`'s row says that a draft waits there. The open room's does not: its
    /// message box shows the draft itself.
    fn says_draft(&self, room: &RoomId) -> bool {
        self.drafted.contains(room) && !matches!(&self.state.open, RoomOpenState::Open { room: open } if open == room)
    }

    /// Show the files handed straight to somebody.
    pub fn show_direct_files(&mut self, files: Arc<[DirectFileVm]>) {
        self.direct_files = files;
    }

    /// Show the rooms the user was removed from.
    pub fn show_removed(&mut self, removed: Vec<RemovedVm>) {
        self.removed = removed;
    }

    /// Take the core's room menu: `None` while it is closed.
    pub fn show_menu(&mut self, menu: Option<RoomMenuVm>) {
        let before = self.menu.take();
        self.menu = menu.map(|vm| {
            let before = before.filter(|before| before.vm.room == vm.room);
            let (section, code) = before.map_or((None, None), |menu| (menu.section, menu.code));
            OpenMenu { vm, section, code }
        });
    }

    /// Drag this over the list, or nothing any more.
    pub fn set_dragged(&mut self, dragged: Option<Dragged>) {
        self.dragged = dragged;
    }

    /// What `room` is dragged as, when its heading is one that is put in order by hand, and
    /// what is dragged now that may be dropped on it.
    fn drag(&self, room: &RoomId) -> (Option<Dragged>, Option<Dragged>) {
        let by_hand = |section: &&SectionVm| {
            matches!(section.section, RoomSection::Favourites | RoomSection::Own(_))
                && section.rooms.contains(room)
        };
        let Some(section) = self.nav.sections.iter().find(by_hand) else {
            return (None, None);
        };
        let held = self.dragged.as_ref().filter(|held| {
            matches!(held, Dragged::Room(held) if held != room && section.rooms.contains(held))
        });
        (Some(Dragged::Room(room.clone())), held.cloned())
    }

    /// The room on screen.
    const fn open_room(&self) -> Option<&RoomId> {
        match &self.state.open {
            RoomOpenState::Open { room } => Some(room),
            _ => None,
        }
    }

    /// The menu open on one of the rows.
    #[must_use]
    pub fn menu(&self) -> Option<&RoomMenuVm> {
        self.menu.as_ref().map(|menu| &menu.vm)
    }

    /// Show the headings of the user's own in the open menu, with `typed` as the name of a new
    /// one; or the rest of the menu.
    pub fn pick_section(&mut self, typed: Option<String>) {
        if let Some(menu) = &mut self.menu {
            menu.section = typed;
        }
    }

    /// Show the code page in the open menu, or the rest of the menu.
    pub fn show_code(&mut self, code: Option<RoomCode>) {
        if let Some(menu) = &mut self.menu {
            menu.code = code;
        }
    }

    /// Whether the menu of `room` waits for its code.
    #[must_use]
    pub fn awaits_code(&self, room: &RoomId) -> bool {
        self.menu
            .as_ref()
            .is_some_and(|menu| menu.vm.room == *room && menu.code == Some(RoomCode::Making))
    }

    /// Keep the core's rail, which picks the rows to show. Shared, not copied.
    pub fn show_nav(&mut self, nav: Arc<NavVm>) {
        self.nav = nav;
        self.pick_visible();
    }

    /// Find the rows the rail picks, once for all the frames that draw them.
    fn pick_visible(&mut self) {
        let room = |id: &RoomId| self.placed.get(id).copied();
        let sections = &self.nav.sections;
        self.visible = if sections.is_empty() {
            self.nav.visible.iter().filter_map(room).collect()
        } else {
            let heading = |(index, section): (usize, &SectionVm)| {
                // Every heading is as tall as the next, whatever it says.
                let row = Row {
                    key: key(&section.section),
                    version: 0,
                    gap: 8,
                };
                (Line::Section(index), row)
            };
            sections
                .iter()
                .enumerate()
                .flat_map(|at| {
                    std::iter::once(heading(at)).chain(at.1.rooms.iter().filter_map(room))
                })
                .collect()
        };
    }

    /// The rows last shown, in list order.
    #[must_use]
    pub fn rows(&self) -> &[RoomRow] {
        &self.rows
    }

    /// The rooms view-model last shown.
    #[must_use]
    pub const fn state(&self) -> &RoomsVm {
        &self.state
    }

    /// The row of `room`, if the list has it.
    #[must_use]
    pub fn row(&self, room: &RoomId) -> Option<&RoomRow> {
        self.rows.iter().find(|row| row.id == *room)
    }

    /// The rows the rail picks, in list order.
    fn visible(&self) -> impl Iterator<Item = &RoomRow> {
        self.visible
            .iter()
            .filter_map(|&(line, _)| match line {
                Line::Room(index) => self.rows.get(index),
                Line::Section(_) => None,
            })
    }

    /// The space whose rooms the list shows, if it is one.
    fn space(&self) -> Option<&RoomId> {
        match &self.nav.shown {
            RailEntry::Space(space) => Some(space),
            _ => None,
        }
    }

    /// The pictures the list shows: each visible room's, and each picture of who is in its
    /// call, at avatar size.
    #[must_use]
    pub fn wanted_pictures(&self) -> Vec<Wanted> {
        self.visible()
            .flat_map(|row| {
                let people = row.call.iter().filter_map(|person| person.avatar.as_ref());
                row.avatar.iter().chain(people)
            })
            .map(|key| (MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
            .collect()
    }

    /// The list, with each room's picture from `pictures` once it has loaded.
    #[must_use]
    pub fn view<'a>(&'a self, pictures: &'a Pictures, open: Option<Menu>) -> Element<'a, Message> {
        let heading = if self.nav.title.is_empty() {
            tr!("Rooms")
        } else {
            &self.nav.title
        };
        let heading = container(
            text(heading)
                .size(look::size::TITLE)
                .font(semibold())
                .style(look::main_text),
        )
        .width(Fill)
        .padding([6, 8]);
        let heading = row![heading]
            .extend(self.space().map(space_settings))
            .push(room_filter::view(
                &self.nav,
                self.picking_filter,
                &self.marking,
            ))
            .extend(self.state.loaded.then(|| {
                menu::under(Menu::AddRoom, open, Icon::Plus, tr!("Add or find a room"), || {
                    DialogsArea::openers(self.space(), &self.keys)
                })
            }))
            .align_y(Center);
        let mut list = column![heading.boxed()].spacing(2).width(iced::Fill);
        if let Some(files) = direct_files::view(&self.direct_files) {
            list = list.push(files);
        }
        if let Some(removed) = removed::view(&self.removed) {
            list = list.push(removed);
        }
        if let Some(failure) = &self.state.list_failure {
            list = list.push(quiet(failure.to_string()));
        } else if let Some(empty) = self.nav.empty {
            list = list.push(quiet((self.text)(empty).to_owned()));
        }
        if self.state.loaded {
            list = list.push(dialogs::line(
                Icon::AtSign,
                tr(MENTIONS),
                Message::Search(SearchMsg::Mentions),
            ));
            list = list.push(dialogs::line(
                Icon::Smile,
                tr(friends::TITLE),
                Message::Friends(FriendsMsg::Open),
            ));
            list = list.push(dialogs::line(
                Icon::Phone,
                tr(CALLS),
                Message::PastCalls(PastCallsMsg::Open),
            ));
            list = list.push(dialogs::line(
                Icon::Star,
                tr(SAVED_MESSAGES),
                Message::Saved(SavedMsg::Open),
            ));
        }
        if !self.visible.is_empty() {
            // A row is as tall with its pictures as without, so they are not in its version.
            let rows = self.visible.iter().map(|&(_, row)| row).collect();
            let build = |at: usize| {
                let mut pieces = RowPieces::default();
                match self.visible.get(at).map(|&(line, _)| line) {
                    Some(Line::Section(index)) => {
                        if let Some(section) = self.nav.sections.get(index) {
                            return section_heading(section);
                        }
                    }
                    Some(Line::Room(index)) => {
                        if let Some(row) = self.rows.get(index) {
                            row.draw(&mut pieces);
                            pieces.drafted = self.says_draft(&row.id);
                        }
                    }
                    None => {}
                }
                let drag = pieces.id.as_ref().map_or_default(|id| self.drag(id));
                pieces.view(pictures, self.menu.as_ref(), self.open_room(), drag)
            };
            list = list.push(NearRows::new(rows, build).boxed());
        }
        // As tall as its place also with few rooms, as its menus open within it.
        fling(scrollable(list).height(iced::Fill).boxed())
    }
}

/// The button beside a space's name that opens its settings.
fn space_settings(space: &RoomId) -> Element<'static, Message> {
    let press = focusable_button(
        crate::icons::tinted(Icon::Settings, 14.0, look::faint),
        Message::RoomInfo(RoomInfoMsg::Space(space.clone())),
    )
    .named(tr!("Space settings"))
    .padding([6, 8])
    .style(look::ghost);
    let words = container(text(tr!("Space settings")).size(look::size::SMALL))
        .padding([4, 8])
        .style(look::raised);
    container(tooltip(press, words).position(tooltip::Position::Bottom))
        .id(SPACE_SETTINGS)
        .boxed()
}

/// One row's pieces, gathered to draw it.
#[derive(Default)]
struct RowPieces {
    id: Option<RoomId>,
    name: String,
    /// The room's picture, if it has one.
    avatar: Option<MediaKey>,
    /// The badge and the mentions, when something is new.
    unread: Option<(UnreadBadge, u32)>,
    call: Vec<CallPerson>,
    missed_call: bool,
    tag: RoomTag,
    /// The user is asked in and has not answered.
    invited: bool,
    /// Something is written there and not sent.
    drafted: bool,
}

impl RoomRowParts for RowPieces {
    fn room(&mut self, id: &RoomId, _kind: &RoomKind, membership: Membership) {
        self.id = Some(id.clone());
        self.invited = membership == Membership::Invited;
    }

    fn name(&mut self, name: &str) {
        name.clone_into(&mut self.name);
    }

    fn avatar(&mut self, uri: &str) {
        self.avatar = Some(MediaKey::new(uri));
    }

    fn unread(&mut self, badge: UnreadBadge, mentions: u32) {
        self.unread = Some((badge, mentions));
    }

    fn call(&mut self, people: &[CallPerson]) {
        people.clone_into(&mut self.call);
    }

    fn missed_call(&mut self) {
        self.missed_call = true;
    }

    fn tag(&mut self, tag: RoomTag) {
        self.tag = tag;
    }

    // Nothing in iced acts on a room's powers from its row yet.
    fn capabilities(&mut self, _moderate: Option<&CanModerate>, _edit_room: Option<&CanEditRoom>) {}
}

/// The diameter of the dot that marks a call going on in a room.
const LIVE_DOT: f32 = 7.0;

/// The word on a room with something written and not sent.
pub const DRAFT: &str = "Draft";

/// The word on a room the user is asked into and has not answered.
pub const INVITE: &str = "Invite";

/// The size of the star that marks a favourite.
const STAR: f32 = 12.0;
/// How tall a section's heading is.
const SECTION_HEIGHT: f32 = 24.0;

impl RowPieces {
    fn mentioned(&self) -> bool {
        self.unread.is_some_and(|(_, mentions)| mentions > 0)
    }

    /// The row: the room's disc, its name (bold while anything is new), a live dot while a
    /// call is going, a word when one was missed, and the unread pill (lit when the user is mentioned); then who is in
    /// the call, one line each, so the user sees who they would join.
    fn view<'a>(
        self,
        pictures: &Pictures,
        menu: Option<&'a OpenMenu>,
        open: Option<&RoomId>,
        (what, held): (Option<Dragged>, Option<Dragged>),
    ) -> Element<'a, Message> {
        let Some(id) = self.id.clone() else {
            return Space::new().boxed();
        };
        let mentioned = self.mentioned();
        // One line, as the row is one line tall.
        let mut name = text(self.name.clone())
            .size(look::size::BODY)
            .width(Fill)
            .wrapping(text::Wrapping::None)
            .ellipsis(text::Ellipsis::End)
            .style(if self.tag == RoomTag::LowPriority {
                look::faint_text
            } else {
                look::quiet_text
            });
        if self.unread.is_some() || self.invited {
            name = name.style(look::main_text).font(Font {
                weight: font::Weight::Bold,
                ..Font::DEFAULT
            });
        }
        let picture = self.avatar.as_ref().and_then(|key| avatar(pictures, key));
        let mut line = row![disc(id.as_str(), &self.name, picture, ROW_DISC), name]
            .spacing(8)
            .height(look::space::ROW)
            .align_y(Center);
        if !self.call.is_empty() {
            line = line.push(
                container(Space::new())
                    .width(LIVE_DOT)
                    .height(LIVE_DOT)
                    .style(live_dot)
                    .boxed(),
            );
        }
        line = line.extend(self.invited.then(|| word(tr_in("room list", INVITE), look::accent)));
        if self.missed_call {
            line = line.push(word(tr!("Missed call"), look::alarm));
        }
        if self.drafted {
            line = line.push(word(tr(DRAFT), look::faint));
        }
        if self.tag == RoomTag::Favourite {
            line = line.push(icons::tinted(Icon::Star, STAR, look::faint).boxed());
        }
        if let Some(pill) = self
            .unread
            .and_then(|(badge, mentions)| badge.pill(mentions))
        {
            line = line.push(
                container(text(pill).size(look::size::CAPTION))
                    .padding([1, 6])
                    .style(move |theme| pill_style(theme, mentioned))
                    .boxed(),
            );
        }
        let button = focusable_button(line, Message::OpenRoom(id.clone()))
            .id(room_menu::row_id(&id))
            .on_menu(Message::RoomMenu(RoomMenuMsg::OpenByKey(id.clone())))
            .width(Fill)
            .padding([0, 6])
            .style(look::row(open == Some(&id)));
        let button = mouse_area(button)
            .on_right_press(Message::RoomMenu(RoomMenuMsg::Open(id.clone())));
        let button = draggable(button, what, held, false);
        let button = room_menu::under(button, &id, menu, open == Some(&id));
        if self.call.is_empty() {
            return button;
        }
        let people = self
            .call
            .iter()
            .fold(column![].spacing(2), |people, person| {
                people.push(
                    row![
                        disc(
                            person.user.as_str(),
                            &person.name,
                            person
                                .avatar
                                .as_ref()
                                .and_then(|key| avatar(pictures, &MediaKey::new(Arc::clone(key)))),
                            CALLER_DISC,
                        ),
                        text(person.name.to_string())
                            .size(look::size::SMALL)
                            .style(look::quiet_text)
                    ]
                    .spacing(6)
                    .align_y(Center),
                )
            });
        column![
            button,
            container(people)
                .padding([2, 0])
                .padding(Padding::ZERO.left(34))
        ]
        .spacing(2)
        .boxed()
    }
}

/// A small word at the end of a row.
fn word<'a>(says: &'static str, color: fn(&Theme) -> Color) -> Element<'a, Message> {
    text(says).size(look::size::CAPTION).style(look::in_colour(color)).boxed()
}

/// The picture `key` at avatar size, if the window holds it.
pub(crate) fn avatar<'a>(pictures: &'a Pictures, key: &MediaKey) -> Option<&'a Shown> {
    pictures.get(key, PictureSize::Avatar)
}

/// A round disc `size` across: `picture` once it has loaded, else `name`'s initial in the
/// colour `id` picks.
pub(crate) fn disc<'a>(id: &str, name: &str, picture: Option<&Shown>, size: f32) -> Element<'a, Message> {
    let style = container::Style {
        border: Border::default().rounded(disc_radius(size)),
        ..disc_style(id)
    };
    let letter = container(
        text(initial(name))
            .size(size * 0.55)
            .font(semibold())
            .color(Color::WHITE),
    )
    .center(size)
    .style(move |_| style)
    .boxed();
    round_picture(picture, size, letter)
}

/// A room's disc in its row.
const ROW_DISC: f32 = look::space::LIST_AVATAR;
/// The disc of someone in a room's call, under its row.
const CALLER_DISC: f32 = 16.0;

/// The weight of headings and avatar letters.
const fn semibold() -> Font {
    Font {
        weight: font::Weight::Semibold,
        ..Font::DEFAULT
    }
}

/// A section's heading, which folds its rooms away or shows them. While they are folded it says
/// what is new in them.
fn section_heading<'a>(section: &SectionVm) -> Element<'a, Message> {
    let chevron = if section.folded {
        Icon::ChevronRight
    } else {
        Icon::ChevronDown
    };
    let RailUnread {
        count,
        mentioned,
        unread,
    } = section.unread;
    let style = if unread { look::main_text } else { look::faint_text };
    let mut line = row![
        icons::tinted(chevron, 14.0, look::faint),
        // Cut off, as a space's name can be longer than the list is wide.
        container(
            text(section.title.to_string())
                .wrapping(text::Wrapping::None)
                .size(look::size::SMALL)
                .style(style)
        )
        .width(Fill)
        .clip(true)
    ]
    .spacing(6)
    .height(SECTION_HEIGHT)
    .align_y(Center);
    if count > 0 {
        line = line.push(
            container(text(count.to_string()).size(look::size::CAPTION).color(Color::WHITE))
                .padding([1, 6])
                .style(move |theme| pill_style(theme, mentioned))
                .boxed(),
        );
    }
    let fold = FilterMsg::Fold(section.section.clone(), !section.folded);
    focusable_button(line, Message::RoomFilter(fold))
        .width(Fill)
        .padding([0, 6])
        .style(look::ghost)
        .boxed()
}

/// A quiet line in the list, such as why it is empty.
fn quiet<'a>(line: String) -> Element<'a, Message> {
    container(text(line).size(look::size::SMALL).style(look::faint_text))
        .padding([4, 8])
        .boxed()
}

fn live_dot(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(theme.palette().success.base.color)),
        border: Border::default().rounded(LIVE_DOT / 2.0),
        ..container::Style::default()
    }
}

/// The unread pill: a quiet frost, lit pink when the user is mentioned. The rail's pills look
/// the same.
#[must_use]
pub fn pill_style(theme: &Theme, mentioned: bool) -> container::Style {
    let fill = if mentioned {
        look::mention(theme)
    } else {
        look::badge(theme)
    };
    container::Style {
        background: Some(Background::Color(fill)),
        text_color: Some(look::count(theme, mentioned)),
        border: Border::default().rounded(8.0),
        ..container::Style::default()
    }
}

#[cfg(test)]
mod tests {
    use iced_test::simulator;
    use photon_api::UserId;

    use super::*;

    fn words(id: MessageId) -> &'static str {
        match id {
            MessageId::NoRoomsInSpace => "No rooms in this space",
            _ => "other words",
        }
    }

    /// `rows` shown under an entry that lists them all.
    fn shown(rows: &[RoomRow]) -> RoomListArea {
        let mut area = RoomListArea::new(words);
        area.show_rooms(&rows.into(), &RoomsVm::default());
        area.show_nav(Arc::new(NavVm {
            visible: rows.iter().map(|row| row.id.clone()).collect(),
            empty: None,
            ..NavVm::default()
        }));
        area
    }

    #[test]
    fn the_list_shows_only_the_rooms_the_rail_picks_under_its_title() {
        let mut area = shown(&[
            row("!a:example.org", "general"),
            row("!b:example.org", "design"),
        ]);
        area.show_nav(Arc::new(NavVm {
            title: "Work".into(),
            visible: Arc::from([RoomId::new("!b:example.org")]),
            empty: None,
            ..NavVm::default()
        }));
        let pictures = Pictures::default();
        let mut ui = simulator(area.view(&pictures, None));
        assert!(ui.find("Work").is_ok());
        assert!(ui.find("design").is_ok());
        assert!(ui.find("general").is_err());
    }

    #[test]
    fn a_room_whose_call_was_missed_says_so() {
        let area = shown(&[RoomRow {
            missed_call: true,
            ..row("!a:example.org", "Ana")
        }]);
        assert!(
            simulator(area.view(&Pictures::default(), None))
                .find("Missed call")
                .is_ok()
        );
    }

    #[test]
    fn an_entry_with_no_rooms_says_so_in_the_cores_words() {
        let mut area = shown(&[]);
        area.show_nav(Arc::new(NavVm {
            empty: Some(MessageId::NoRoomsInSpace),
            ..NavVm::default()
        }));
        assert!(
            simulator(area.view(&Pictures::default(), None))
                .find("No rooms in this space")
                .is_ok()
        );
    }

    fn row(id: &str, name: &str) -> RoomRow {
        RoomRow::new(RoomId::new(id), name)
    }

    #[test]
    fn a_room_shows_its_name_and_its_initial() {
        let area = shown(&[row("!a:example.org", "general")]);
        let pictures = Pictures::default();
        let mut ui = simulator(area.view(&pictures, None));
        assert!(ui.find("general").is_ok());
        assert!(ui.find("G").is_ok());
    }

    fn pictured(id: &str, name: &str, avatar: &str) -> RoomRow {
        RoomRow {
            avatar: Some(Arc::from(avatar)),
            ..row(id, name)
        }
    }

    #[test]
    fn a_rooms_picture_takes_the_place_of_its_initial_once_loaded() {
        let area = shown(&[pictured("!a:example.org", "general", "mxc://example.org/g")]);
        assert!(
            simulator(area.view(&Pictures::default(), None)).find("G").is_ok(),
            "no initial while the picture is missing"
        );
        let mut pictures = Pictures::default();
        pictures.hold_ready("mxc://example.org/g", PictureSize::Avatar);
        let mut ui = simulator(area.view(&pictures, None));
        assert!(
            ui.find("G").is_err(),
            "the initial shows over a loaded picture"
        );
        assert!(ui.find("general").is_ok());
    }

    #[test]
    fn the_list_wants_each_shown_rooms_picture_and_its_callers_at_avatar_size() {
        let mut area = shown(&[
            RoomRow {
                call: Arc::from([
                    CallPerson {
                        user: UserId::new("@ana:example.org"),
                        name: "Ana".into(),
                        avatar: Some(Arc::from("mxc://example.org/ana")),
                    },
                    CallPerson {
                        user: UserId::new("@bo:example.org"),
                        name: "Bo".into(),
                        avatar: None,
                    },
                ]),
                ..pictured("!a:example.org", "general", "mxc://example.org/g")
            },
            pictured("!b:example.org", "hidden", "mxc://example.org/h"),
            row("!c:example.org", "plain"),
        ]);
        area.show_nav(Arc::new(NavVm {
            visible: Arc::from([RoomId::new("!a:example.org"), RoomId::new("!c:example.org")]),
            empty: None,
            ..NavVm::default()
        }));
        let avatar = |key: &str| (MediaKey::new(key), PictureSize::Avatar);
        assert_eq!(
            area.wanted_pictures(),
            vec![
                avatar("mxc://example.org/g"),
                avatar("mxc://example.org/ana")
            ]
        );
    }

    #[test]
    fn a_callers_picture_takes_the_place_of_their_initial() {
        let area = shown(&[RoomRow {
            call: Arc::from([CallPerson {
                user: UserId::new("@ana:example.org"),
                name: "Ana".into(),
                avatar: Some(Arc::from("mxc://example.org/ana")),
            }]),
            ..row("!a:example.org", "Standup")
        }]);
        let mut pictures = Pictures::default();
        pictures.hold_ready("mxc://example.org/ana", PictureSize::Avatar);
        let mut ui = simulator(area.view(&pictures, None));
        assert!(ui.find("Ana").is_ok());
        assert!(
            ui.find("A").is_err(),
            "the initial shows over a loaded picture"
        );
    }

    #[test]
    fn an_unread_room_shows_its_count() {
        let area = shown(&[RoomRow {
            unread: UnreadBadge::Count(3),
            ..row("!a:example.org", "General")
        }]);
        assert!(simulator(area.view(&Pictures::default(), None)).find("3").is_ok());
    }

    #[test]
    fn a_mention_shows_when_it_counts_more() {
        let area = shown(&[RoomRow {
            unread: UnreadBadge::Dot,
            mentions: 2,
            ..row("!a:example.org", "General")
        }]);
        assert!(simulator(area.view(&Pictures::default(), None)).find("2").is_ok());
    }

    #[test]
    fn a_room_with_nothing_that_notifies_shows_no_pill() {
        let mut pieces = RowPieces::default();
        RoomRow {
            unread: UnreadBadge::Dot,
            ..row("!a:example.org", "General")
        }
        .draw(&mut pieces);
        assert!(pieces.unread.is_some(), "the name is still bold");
        assert!(!pieces.mentioned());
        assert_eq!(pieces.unread.and_then(|(badge, n)| badge.pill(n)), None);
    }

    #[test]
    fn the_live_dot_is_a_round_success_coloured_mark() {
        let theme = Theme::Light;
        let style = live_dot(&theme);
        assert_eq!(
            style.background,
            Some(Background::Color(theme.palette().success.base.color))
        );
        assert_eq!(style.border, Border::default().rounded(LIVE_DOT / 2.0));
    }

    #[test]
    fn the_pill_is_rounded_and_lit_for_a_mention() {
        let theme = Theme::Light;
        let quiet = pill_style(&theme, false);
        let lit = pill_style(&theme, true);
        assert_eq!(
            quiet.background,
            Some(Background::Color(look::badge(&theme)))
        );
        assert_eq!(
            lit.background,
            Some(Background::Color(look::mention(&theme)))
        );
        assert_eq!(lit.border, Border::default().rounded(8.0));
    }

    #[test]
    fn a_mention_lights_the_pill() {
        let mut pieces = RowPieces::default();
        RoomRow {
            unread: UnreadBadge::Count(1),
            mentions: 1,
            ..row("!a:example.org", "General")
        }
        .draw(&mut pieces);
        assert!(pieces.mentioned());
    }

    #[test]
    fn who_is_in_a_rooms_call_shows_under_it() {
        let people: Arc<[CallPerson]> = Arc::from([
            CallPerson {
                user: UserId::new("@ana:example.org"),
                name: "Ana".into(),
                avatar: None,
            },
            CallPerson {
                user: UserId::new("@bo:example.org"),
                name: "Bo".into(),
                avatar: None,
            },
        ]);
        let area = shown(&[RoomRow {
            call: people,
            ..row("!a:example.org", "Standup")
        }]);
        let pictures = Pictures::default();
        let mut ui = simulator(area.view(&pictures, None));
        assert!(ui.find("Ana").is_ok());
        assert!(ui.find("Bo").is_ok());
    }

    #[test]
    fn a_room_that_only_moves_is_not_measured_again() {
        let general = row("!a:example.org", "General");
        let other = row("!b:example.org", "Plans");
        let called = RoomRow {
            call: Arc::from([CallPerson {
                user: UserId::new("@ana:example.org"),
                name: "Ana".into(),
                avatar: None,
            }]),
            ..general.clone()
        };
        let mut area = shown(&[general.clone(), other.clone()]);
        let version = |area: &RoomListArea| area.visible.first().map(|(_, row)| row.version);
        let first = version(&area);
        area.show_rooms(&Arc::from([other.clone(), general]), &RoomsVm::default());
        assert_eq!(version(&area), first);
        area.show_rooms(&Arc::from([other, called]), &RoomsVm::default());
        assert_ne!(version(&area), first, "a call under the row did not count");
    }

    #[test]
    fn a_click_on_the_row_opens_the_room() {
        let area = shown(&[RoomRow {
            unread: UnreadBadge::Count(3),
            ..row("!a:example.org", "General")
        }]);
        let pictures = Pictures::default();
        let mut ui = simulator(area.view(&pictures, None));
        let _ = ui.click("General");
        let opened = ui.into_messages().any(
            |message| matches!(&message, Message::OpenRoom(id) if id.as_str() == "!a:example.org"),
        );
        assert!(opened);
    }
}

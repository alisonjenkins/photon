//! The spaces rail: the narrow column left of the room list. One button per entry, People,
//! Home, then each top-level space, each with its unread pill; the shown entry is lit.
//!
//! A space with a picture shows it once loaded, and its initial until then.
//!
//! The core owns which entry is shown (`NavigationApi`); a press asks it to show another.

use std::sync::Arc;

use iced::Widget as _;
use iced::alignment::Vertical::Top;
use iced::widget::scrollable::Direction;
use iced::widget::scrollable::Scrollbar;
use iced::widget::{button, column, container, row, scrollable, text, tooltip};
use iced::{Background, Border, Color, Element, Fill, Shrink, Theme};
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::navigation::{NavVm, RailEntry, RailItem, RailUnread};
use photon_api::space_folders::{FolderChange, RailPart, RailRow, SpaceFolder, folder_of, rail_rows};
use photon_text::tr;

use crate::dialogs::DialogMsg;
use crate::drag::Dragged;
use crate::drag::draggable;
use crate::focusable_button::focusable_button;
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::media::round_picture;
use crate::mentions::initial;
use crate::room_list::pill_style;
use crate::shell::Message;
use crate::space_folders::SpaceFoldersMsg;

/// The button that makes a space, for a test to press.
pub const NEW_SPACE: &str = "rail-new-space";

/// The spaces rail as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct RailArea {
    nav: Arc<NavVm>,
    folders: Arc<Vec<SpaceFolder>>,
    /// What is dragged now, also when the rail takes none of it.
    dragged: Option<Dragged>,
}

impl RailArea {
    /// Drag this over the rail, or nothing any more.
    pub fn set_dragged(&mut self, dragged: Option<Dragged>) {
        self.dragged = dragged;
    }

    pub(crate) const fn is_dragging(&self) -> bool {
        self.dragged.is_some()
    }

    /// `content`, which is dragged as `part` and takes what may be dropped beside or in it.
    fn part<'a>(&self, part: RailPart, content: Element<'a, Message>) -> Element<'a, Message> {
        let onto_folder = matches!(part, RailPart::Folder(_));
        let what = Dragged::Rail(part);
        let held = self.dragged.as_ref().filter(|held| match held {
            Dragged::Room(_) => false,
            Dragged::Rail(_) => **held != what,
        });
        // A folder goes in no other.
        let holds = onto_folder && matches!(held, Some(Dragged::Rail(RailPart::Space(_))));
        let held = held.cloned();
        draggable(content, Some(what), held, holds)
    }

    /// Keep the core's rail. Shared, not copied.
    pub fn show_nav(&mut self, nav: Arc<NavVm>) {
        self.nav = nav;
    }

    /// Keep the core's folders. Shared, not copied.
    pub fn show_folders(&mut self, folders: Arc<Vec<SpaceFolder>>) {
        self.folders = folders;
    }

    pub(crate) fn items(&self) -> &[RailItem] {
        &self.nav.rail
    }

    pub(crate) fn folders(&self) -> &[SpaceFolder] {
        &self.folders
    }

    /// Whether the user hid the rail.
    #[must_use]
    pub fn is_hidden(&self) -> bool {
        self.nav.rail_hidden
    }

    /// Each space's picture, at avatar size.
    #[must_use]
    pub fn wanted_pictures(&self) -> Vec<Wanted> {
        self.nav
            .rail
            .iter()
            .filter_map(|item| item.avatar.as_ref())
            .map(|key| (MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
            .collect()
    }

    /// The rail, with each space's picture from `pictures` once it has loaded. `foot` stays at
    /// its lower end, however many spaces there are.
    #[must_use]
    pub fn view<'a>(
        &'a self,
        pictures: &Pictures,
        foot: Option<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let rows = rail_rows(&self.nav.rail, &self.folders)
            .into_iter()
            .map(|row| match row {
                RailRow::Entry(item) => self.entry(item, pictures),
                RailRow::Folder {
                    folder,
                    spaces,
                    unread,
                } => self.folder(folder, &spaces, unread, pictures),
            });
        let mut rail = column(rows).spacing(6).width(Shrink).push(new_space());
        let is_space = |item: &&RailItem| matches!(item.entry, RailEntry::Space(_));
        if self.nav.rail.iter().filter(is_space).nth(1).is_some() {
            rail = rail.push(
                focusable_button(
                    text(tr(FOLDERS)).size(look::size::CAPTION),
                    Message::SpaceFolders(SpaceFoldersMsg::Open),
                )
                .padding([4, 2])
                .style(look::ghost)
                .boxed(),
            );
        }
        // Its bar would take room from the icons; the wheel and a touch move it.
        let bar = Scrollbar::new().width(0).scroller_width(0);
        let spaces = scrollable(rail).direction(Direction::Vertical(bar)).height(Fill);
        column![spaces].extend(foot).spacing(8).height(Fill).boxed()
    }

    fn entry<'a>(&self, item: &'a RailItem, pictures: &Pictures) -> Element<'a, Message> {
        let icon = icon(item, item.entry == self.nav.shown, pictures);
        match &item.entry {
            RailEntry::Space(space) => self.part(RailPart::Space(space.clone()), icon),
            RailEntry::People | RailEntry::Home => icon,
        }
    }

    /// A folder: its button, then its spaces while it is open. Closed, it is lit while one of
    /// its spaces is shown, and has the pill for what is new in them.
    fn folder<'a>(
        &self,
        folder: &'a SpaceFolder,
        spaces: &[&'a RailItem],
        unread: RailUnread,
        pictures: &Pictures,
    ) -> Element<'a, Message> {
        let toggle = |face, lit| {
            let turned = FolderChange::SetOpen(folder.id, !folder.open);
            let press = focusable_button(
                container(face).center(ICON),
                Message::SpaceFolders(SpaceFoldersMsg::Change(turned)),
            )
            .named(folder.title())
            .padding(0)
            .style(move |theme, status| icon_style(theme, status, lit));
            let name = container(text(folder.title()).size(look::size::SMALL))
                .padding([4, 8])
                .style(look::raised);
            tooltip(press, name).position(tooltip::Position::Right).gap(4)
        };
        let name = container(
            text(folder.title())
                .size(look::size::CAPTION)
                .style(look::quiet_text)
                .wrapping(text::Wrapping::None),
        )
        .width(ICON)
        .clip(true);
        if folder.open {
            let fold = icons::tinted(Icon::ChevronUp, 16.0, look::quiet).boxed();
            let inside = spaces.iter().map(|item| self.entry(item, pictures));
            let head = self.part(RailPart::Folder(folder.id), toggle(fold, false).boxed());
            return container(column![head, name].extend(inside).spacing(6))
                .style(open_folder)
                .boxed();
        }
        let lit = folder_of(&self.nav.shown, &self.folders).is_some_and(|it| it.id == folder.id);
        let faces = spaces
            .iter()
            .take(4)
            .map(|item| face(item, SMALL_FACE, look::size::CAPTION, look::quiet, pictures))
            .map(|face| container(face).center(SMALL_FACE).boxed());
        let faces = container(row(faces).spacing(2).wrap().vertical_spacing(2))
            .width(2.0_f32.mul_add(SMALL_FACE, 2.0))
            .boxed();
        let closed = column![
            row![toggle(faces, lit), mark(unread)]
                .spacing(2)
                .align_y(Top),
            name
        ]
        .spacing(2);
        self.part(RailPart::Folder(folder.id), closed.boxed())
    }
}

/// The button at the rail's foot that opens the card of folders and the spaces' order.
pub const FOLDERS: &str = "Arrange";

/// The button under the spaces that makes another.
fn new_space() -> Element<'static, Message> {
    let press = focusable_button(
        container(icons::tinted(Icon::Plus, 18.0, look::quiet)).center(ICON),
        Message::Dialog(DialogMsg::OpenCreateSpace),
    )
    .named(tr!("Create a space"))
    .padding(0)
    .style(|theme, status| icon_style(theme, status, false));
    let words = container(text(tr!("Create a space")).size(look::size::SMALL))
        .padding([4, 8])
        .style(look::raised);
    container(tooltip(press, words).position(tooltip::Position::Right))
        .id(NEW_SPACE)
        .boxed()
}

/// What an icon shows: `@` for People, `#` for Home, the space's initial otherwise.
fn glyph(item: &RailItem) -> String {
    match item.entry {
        RailEntry::People => "@".to_owned(),
        RailEntry::Home => "#".to_owned(),
        RailEntry::Space(_) => initial(&item.title),
    }
}

/// What stands for `item`: its picture once loaded, `size` across, its glyph until then.
fn face<'a>(
    item: &RailItem,
    size: f32,
    letters: impl Into<iced::Pixels>,
    color: fn(&Theme) -> Color,
    pictures: &Pictures,
) -> Element<'a, Message> {
    let picture = item
        .avatar
        .as_ref()
        .and_then(|key| pictures.get(&MediaKey::new(Arc::clone(key)), PictureSize::Avatar));
    round_picture(
        picture,
        size,
        text(glyph(item)).size(letters).style(look::in_colour(color)).boxed(),
    )
}

/// One rail icon: its glyph on a button, primary when shown, with the entry's unread pill
/// beside it (lit when the user is mentioned), or a quiet dot when only something quiet is new.
fn icon<'a>(item: &'a RailItem, shown: bool, pictures: &Pictures) -> Element<'a, Message> {
    let color = if shown { look::main } else { look::quiet };
    let face = face(item, FACE, look::size::TITLE, color, pictures);
    let press = focusable_button(
        container(face).center(ICON),
        Message::ShowRailEntry(item.entry.clone()),
    )
    .named(&*item.title)
    .padding(0)
    .style(move |theme, status| icon_style(theme, status, shown));
    row![press, mark(item.unread)]
        .spacing(2)
        .align_y(Top)
        .boxed()
}

/// The pill beside an icon.
fn mark<'a>(unread: RailUnread) -> Element<'a, Message> {
    match u64::from(unread.count) {
        0 if unread.unread => container(text("•").size(14).style(look::quiet_text)).boxed(),
        0 => iced::widget::Space::new().width(PILL).boxed(),
        count => container(
            text(photon_api::rooms::badge_text(count).unwrap_or_default())
                .size(look::size::CAPTION),
        )
        .padding([0, 4])
        .style(move |theme| pill_style(theme, unread.mentioned))
        .boxed(),
    }
}

/// The frame around an open folder's button and spaces.
fn open_folder(theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(look::field_fill(theme))),
        border: Border {
            radius: look::radius::CARD.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

/// An icon's width and height.
const ICON: f32 = 36.0;
/// A space's picture inside its icon.
const FACE: f32 = 28.0;
/// One of the spaces on a closed folder's icon.
const SMALL_FACE: f32 = 14.0;

/// An icon: a rounded square of frost, lit with the accent while its entry is shown.
fn icon_style(theme: &Theme, status: button::Status, shown: bool) -> button::Style {
    let base = look::secondary(theme, status);
    if !shown {
        return button::Style {
            border: Border {
                radius: look::radius::CARD.into(),
                ..base.border
            },
            ..base
        };
    }
    button::Style {
        background: Some(Background::Color(look::selected_fill(theme))),
        border: Border {
            color: look::accent(theme),
            width: 1.5,
            radius: look::radius::CARD.into(),
        },
        ..base
    }
}
/// The room the pill takes, so icons line up when one has none.
const PILL: f32 = 16.0;

#[cfg(test)]
mod tests {
    use iced_test::simulator;
    use photon_api::RoomId;

    use super::*;

    fn item(entry: RailEntry, title: &str, unread: RailUnread) -> RailItem {
        RailItem {
            entry,
            title: title.into(),
            avatar: None,
            unread,
        }
    }

    fn area() -> RailArea {
        let work = RailEntry::Space(RoomId::new("!work:example.org"));
        let mut area = RailArea::default();
        area.show_nav(Arc::new(NavVm {
            rail: Arc::from([
                item(RailEntry::People, "People", RailUnread::default()),
                item(
                    RailEntry::Home,
                    "Home",
                    RailUnread {
                        count: 0,
                        mentioned: false,
                        unread: true,
                    },
                ),
                item(
                    work,
                    "work",
                    RailUnread {
                        count: 120,
                        mentioned: true,
                        unread: true,
                    },
                ),
            ]),
            ..NavVm::default()
        }));
        area
    }

    #[test]
    fn the_rail_shows_people_home_and_each_space() {
        let area = area();
        let mut ui = simulator(area.view(&Pictures::default(), None));
        for glyph in ["@", "#", "W"] {
            assert!(ui.find(glyph).is_ok(), "no {glyph}");
        }
    }

    #[test]
    fn a_spaces_picture_takes_the_place_of_its_initial_once_loaded() {
        let mut area = RailArea::default();
        area.show_nav(Arc::new(NavVm {
            rail: Arc::from([RailItem {
                avatar: Some(Arc::from("mxc://example.org/work")),
                ..item(
                    RailEntry::Space(RoomId::new("!work:example.org")),
                    "work",
                    RailUnread::default(),
                )
            }]),
            ..NavVm::default()
        }));
        assert_eq!(
            area.wanted_pictures(),
            vec![(MediaKey::new("mxc://example.org/work"), PictureSize::Avatar)]
        );
        assert!(simulator(area.view(&Pictures::default(), None)).find("W").is_ok());
        let mut pictures = Pictures::default();
        pictures.hold_ready("mxc://example.org/work", PictureSize::Avatar);
        assert!(simulator(area.view(&pictures, None)).find("W").is_err());
    }

    #[test]
    fn a_badge_caps_its_count_and_a_quiet_entry_gets_a_dot() {
        let area = area();
        let mut ui = simulator(area.view(&Pictures::default(), None));
        assert!(ui.find("99+").is_ok());
        assert!(ui.find("•").is_ok());
    }

    #[test]
    fn an_entry_with_nothing_new_has_no_mark() {
        let mut area = RailArea::default();
        area.show_nav(Arc::new(NavVm {
            rail: Arc::from([item(RailEntry::Home, "Home", RailUnread::default())]),
            ..NavVm::default()
        }));
        let mut ui = simulator(area.view(&Pictures::default(), None));
        assert!(ui.find("•").is_err());
    }

    #[test]
    fn a_press_asks_to_show_that_entry() {
        let area = area();
        let mut ui = simulator(area.view(&Pictures::default(), None));
        let _ = ui.click("W");
        let asked = ui.into_messages().any(|message| {
            matches!(&message, Message::ShowRailEntry(RailEntry::Space(id)) if id.as_str() == "!work:example.org")
        });
        assert!(asked);
    }
}

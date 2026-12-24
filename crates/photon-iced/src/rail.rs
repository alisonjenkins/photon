//! The spaces rail: the narrow column left of the room list. One button per entry, People,
//! Home, then each top-level space, each with its unread pill; the shown entry is lit.
//!
//! A space with a picture shows it once loaded, and its initial until then.
//!
//! The core owns which entry is shown (`NavigationApi`); a press asks it to show another.

use std::sync::Arc;

use iced::Widget as _;
use iced::alignment::Vertical::Top;
use iced::widget::{button, column, container, row, text, tooltip};
use iced::{Background, Border, Color, Element, Shrink, Theme};
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::navigation::{NavVm, RailEntry, RailItem};
use photon_api::style;

use crate::dialogs::DialogMsg;
use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::media::round_picture;
use crate::mentions::initial;
use crate::room_list::pill_style;
use crate::shell::Message;

/// The button that makes a space, for a test to press.
pub const NEW_SPACE: &str = "rail-new-space";

/// The spaces rail as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct RailArea {
    nav: Arc<NavVm>,
}

impl RailArea {
    /// Keep the core's rail. Shared, not copied.
    pub fn show_nav(&mut self, nav: Arc<NavVm>) {
        self.nav = nav;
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

    /// The rail, with each space's picture from `pictures` once it has loaded.
    #[must_use]
    pub fn view(&self, pictures: &Pictures) -> Element<'_, Message> {
        self.nav
            .rail
            .iter()
            .fold(column![].spacing(6).width(Shrink), |rail, item| {
                rail.push(icon(item, item.entry == self.nav.shown, pictures))
            })
            .push(new_space())
            .boxed()
    }
}

/// The button under the spaces that makes another.
fn new_space() -> Element<'static, Message> {
    let press = focusable_button(
        container(crate::icons::icon(Icon::Plus, 18.0, look::TEXT_2)).center(ICON),
        Message::Dialog(DialogMsg::OpenCreateSpace),
    )
    .padding(0)
    .style(|theme, status| icon_style(theme, status, false));
    let words = container(text("Create a space").size(look::size::SMALL))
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

/// One rail icon: its glyph on a button, primary when shown, with the entry's unread pill
/// beside it (lit when the user is mentioned), or a quiet dot when only something quiet is new.
fn icon<'a>(item: &'a RailItem, shown: bool, pictures: &Pictures) -> Element<'a, Message> {
    let picture = item
        .avatar
        .as_ref()
        .and_then(|key| pictures.get(&MediaKey::new(Arc::clone(key)), PictureSize::Avatar));
    let face = round_picture(
        picture,
        FACE,
        text(glyph(item))
            .size(look::size::TITLE)
            .color(if shown { look::TEXT } else { look::TEXT_2 })
            .boxed(),
    );
    let press = focusable_button(
        container(face).center(ICON),
        Message::ShowRailEntry(item.entry.clone()),
    )
    .padding(0)
    .style(move |theme, status| icon_style(theme, status, shown));
    let unread = item.unread;
    let mark: Element<'_, Message> = match u64::from(unread.count) {
        0 if unread.unread => container(text("•").size(14).color(look::TEXT_2)).boxed(),
        0 => iced::widget::Space::new().width(PILL).boxed(),
        count => container(
            text(photon_api::rooms::badge_text(count).unwrap_or_default())
                .size(look::size::CAPTION)
                .color(Color::WHITE),
        )
        .padding([0, 4])
        .style(move |theme| pill_style(theme, unread.mentioned))
        .boxed(),
    };
    row![press, mark].spacing(2).align_y(Top).boxed()
}

/// An icon's width and height.
const ICON: f32 = 36.0;
/// A space's picture inside its icon.
const FACE: f32 = 28.0;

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
        background: Some(Background::Color(look::color(style::SELECTED_ROW))),
        border: Border {
            color: look::ACCENT,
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
    use photon_api::navigation::RailUnread;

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
        let mut ui = simulator(area.view(&Pictures::default()));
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
        assert!(simulator(area.view(&Pictures::default())).find("W").is_ok());
        let mut pictures = Pictures::default();
        pictures.hold_ready("mxc://example.org/work", PictureSize::Avatar);
        assert!(simulator(area.view(&pictures)).find("W").is_err());
    }

    #[test]
    fn a_badge_caps_its_count_and_a_quiet_entry_gets_a_dot() {
        let area = area();
        let mut ui = simulator(area.view(&Pictures::default()));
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
        let mut ui = simulator(area.view(&Pictures::default()));
        assert!(ui.find("•").is_err());
    }

    #[test]
    fn a_press_asks_to_show_that_entry() {
        let area = area();
        let mut ui = simulator(area.view(&Pictures::default()));
        let _ = ui.click("W");
        let asked = ui.into_messages().any(|message| {
            matches!(&message, Message::ShowRailEntry(RailEntry::Space(id)) if id.as_str() == "!work:example.org")
        });
        assert!(asked);
    }
}

//! The spaces rail: the narrow column left of the room list. One button per entry, People,
//! Home, then each top-level space, each with its unread pill; the shown entry is lit.
//!
//! The core owns which entry is shown (`NavigationApi`); a press asks it to show another.

use std::sync::Arc;

use iced::Widget as _;
use iced::alignment::Vertical::Top;
use iced::widget::{button, column, container, row, text};
use iced::{Background, Border, Color, Element, Shrink, Theme};
use photon_api::navigation::{NavVm, RailEntry, RailItem};

use crate::focusable_button::focusable_button;
use crate::mentions::initial;
use crate::shell::Message;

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

    #[must_use]
    pub fn view(&self) -> Element<'_, Message> {
        self.nav
            .rail
            .iter()
            .fold(column![].spacing(6).width(Shrink), |rail, item| {
                rail.push(icon(item, item.entry == self.nav.shown))
            })
            .boxed()
    }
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
fn icon(item: &RailItem, shown: bool) -> Element<'_, Message> {
    let press = focusable_button(
        container(text(glyph(item))).center(ICON),
        Message::ShowRailEntry(item.entry.clone()),
    )
    .style(if shown {
        button::primary
    } else {
        button::secondary
    });
    let unread = item.unread;
    let mark: Element<'_, Message> = match u64::from(unread.count) {
        0 if unread.unread => container(text("•").size(14)).boxed(),
        0 => iced::widget::Space::new().width(PILL).boxed(),
        count => container(
            text(photon_api::rooms::badge_text(count).unwrap_or_default())
                .size(11)
                .color(Color::WHITE),
        )
        .padding([0, 4])
        .style(move |theme| pill(theme, unread.mentioned))
        .boxed(),
    };
    row![press, mark].spacing(2).align_y(Top).boxed()
}

/// An icon's width and height.
const ICON: f32 = 36.0;
/// The room the pill takes, so icons line up when one has none.
const PILL: f32 = 16.0;

fn pill(theme: &Theme, mentioned: bool) -> container::Style {
    let palette = theme.palette();
    let fill = if mentioned {
        palette.danger.base.color
    } else {
        palette.primary.base.color
    };
    container::Style {
        background: Some(Background::Color(fill)),
        border: Border::default().rounded(8.0),
        ..container::Style::default()
    }
}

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
        let mut ui = simulator(area.view());
        for glyph in ["@", "#", "W"] {
            assert!(ui.find(glyph).is_ok(), "no {glyph}");
        }
    }

    #[test]
    fn a_badge_caps_its_count_and_a_quiet_entry_gets_a_dot() {
        let area = area();
        let mut ui = simulator(area.view());
        assert!(ui.find("99+").is_ok());
        assert!(ui.find("•").is_ok());
    }

    #[test]
    fn a_press_asks_to_show_that_entry() {
        let area = area();
        let mut ui = simulator(area.view());
        let _ = ui.click("W");
        let asked = ui.into_messages().any(|message| {
            matches!(&message, Message::ShowRailEntry(RailEntry::Space(id)) if id.as_str() == "!work:example.org")
        });
        assert!(asked);
    }
}

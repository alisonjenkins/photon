//! A person's profile card (spec 018).
//!
//! It shows who they are, their status, about text, time zone and the rooms the viewer shares
//! with them. It opens on the cards layer when a sender's name is clicked and fills in as their
//! server answers.

use iced::Element;
use iced::Widget as _;
use iced::widget::{column, row, scrollable, text};
use photon_api::frontend::ProfileView;
use photon_api::profiles::{ProfileCardVm, StatusVm};

use crate::focusable_button::focusable_button;
use crate::shell::Message;

/// The open card as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct ProfileArea {
    card: Option<ProfileCardVm>,
}

impl ProfileView for ProfileArea {
    fn show_profile(&mut self, card: Option<&ProfileCardVm>) {
        self.card = card.cloned();
    }
}

impl ProfileArea {
    /// A card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// The open card, or nothing when none is open.
    #[must_use]
    pub fn view(&self) -> Option<Element<'_, Message>> {
        let card = self.card.as_ref()?;
        let mut lines = column![text(card.title.as_ref()).size(22)].spacing(6);
        if card.title.as_ref() != card.user.as_str() {
            lines = lines.push(text(card.user.as_str()).size(12).boxed());
        }
        if let Some(name) = &card.also_known_as {
            lines = lines.push(text(format!("Also known as {name}")).size(12).boxed());
        }
        if card.is_me {
            lines = lines.push(text("This is you").size(12).boxed());
        }
        if let Some(status) = card.status.as_ref().and_then(status_line) {
            lines = lines.push(text(status).boxed());
        }
        if let Some(about) = &card.about {
            lines = lines.push(
                column![text("About me").size(14), text(about.as_ref())]
                    .spacing(2)
                    .boxed(),
            );
        }
        if let Some(zone) = &card.time_zone {
            lines = lines.push(text(format!("Time zone: {zone}")).size(12).boxed());
        }
        if !card.mutual_rooms.is_empty() {
            let rooms = card.mutual_rooms.iter().fold(
                column![text("Rooms in common").size(14)].spacing(2),
                |rooms, room| rooms.push(text(room.name.as_ref()).size(12).boxed()),
            );
            lines = lines.push(rooms.boxed());
        }
        if card.loading {
            lines = lines.push(text("Loading profile…").size(12).boxed());
        }
        let close = focusable_button(text("Close profile"), Message::CloseProfile);
        Some(
            scrollable(
                column![lines, row![close]]
                    .spacing(12)
                    .padding(16)
                    .width(360),
            )
            .boxed(),
        )
    }
}

/// A status as one line: its emoji, then its text, whichever are set.
fn status_line(status: &StatusVm) -> Option<String> {
    match (status.emoji.as_deref(), status.text.as_deref()) {
        (Some(emoji), Some(words)) => Some(format!("{emoji} {words}")),
        (Some(one), None) | (None, Some(one)) => Some(one.to_owned()),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use iced_test::simulator;
    use photon_api::profiles::MutualRoom;
    use photon_api::{RoomId, UserId};

    use super::*;

    fn shows(area: &ProfileArea, words: &str) -> bool {
        area.view()
            .is_some_and(|view| simulator(view).find(words).is_ok())
    }

    fn bob() -> ProfileCardVm {
        ProfileCardVm::opening(UserId::new("@bob:example.org"), None, false)
    }

    #[test]
    fn no_card_is_drawn_until_one_is_shown() {
        let area = ProfileArea::default();
        assert!(!area.is_open());
        assert!(area.view().is_none());
    }

    #[test]
    fn an_opening_card_shows_the_user_id_and_says_it_is_loading() {
        let mut area = ProfileArea::default();
        area.show_profile(Some(&bob()));
        assert!(area.is_open());
        assert!(shows(&area, "@bob:example.org"));
        assert!(shows(&area, "Loading profile…"));
        assert!(shows(&area, "Close profile"));
    }

    #[test]
    fn a_filled_card_shows_each_field_that_is_set() {
        let mut area = ProfileArea::default();
        area.show_profile(Some(&ProfileCardVm {
            title: Arc::from("Bobby"),
            also_known_as: Some(Arc::from("Bob")),
            status: Some(StatusVm {
                emoji: Some(Arc::from("🎮")),
                text: Some(Arc::from("Gaming")),
            }),
            about: Some(Arc::from("Likes trains")),
            time_zone: Some(Arc::from("Europe/London")),
            mutual_rooms: Arc::from([MutualRoom {
                id: RoomId::new("!games:example.org"),
                name: Arc::from("Games"),
            }]),
            loading: false,
            ..bob()
        }));
        for words in [
            "Bobby",
            "@bob:example.org",
            "Also known as Bob",
            "🎮 Gaming",
            "Likes trains",
            "Time zone: Europe/London",
            "Rooms in common",
            "Games",
        ] {
            assert!(shows(&area, words), "the card does not show {words:?}");
        }
        assert!(!shows(&area, "Loading profile…"));
        assert!(!shows(&area, "This is you"));
    }

    #[test]
    fn showing_none_closes_the_card() {
        let mut area = ProfileArea::default();
        area.show_profile(Some(&bob()));
        area.show_profile(None);
        assert!(!area.is_open());
    }

    #[test]
    fn a_status_with_only_text_or_only_an_emoji_shows_what_is_set() {
        let only = |emoji: Option<&str>, words: Option<&str>| {
            status_line(&StatusVm {
                emoji: emoji.map(Arc::from),
                text: words.map(Arc::from),
            })
        };
        assert_eq!(only(None, Some("Away")).as_deref(), Some("Away"));
        assert_eq!(only(Some("🌙"), None).as_deref(), Some("🌙"));
        assert_eq!(only(None, None), None);
    }
}

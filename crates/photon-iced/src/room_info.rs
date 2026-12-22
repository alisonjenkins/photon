//! The room panel: the open room's picture, name, topic, encryption and size.
//!
//! It opens in the side panel ([`crate::side`]) from the timeline's Room info button, and
//! leads to the member list.

use std::sync::Arc;

use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::text;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::room_info::RoomInfoVm;

use crate::focusable_button::focusable_button;
use crate::leave::LeaveArea;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::room_list::disc;
use crate::shell::Message;
use crate::side;

/// The room's picture across.
const PICTURE: f32 = 72.0;

/// Something about the room panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomInfoMsg {
    /// The Room info button: open the open room's panel, or close it.
    Toggle,
    /// The panel's Close.
    Close,
    /// A read of the room ended; `true` when the panel goes on following it.
    Read(bool),
}

/// The open panel as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct RoomInfoArea {
    panel: Option<RoomInfoVm>,
}

impl RoomInfoArea {
    /// Keep the open panel, or nothing once it closes.
    pub fn show(&mut self, panel: Option<&RoomInfoVm>) {
        self.panel = panel.cloned();
    }

    /// A panel is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.panel.is_some()
    }

    /// The room's picture, at avatar size, while the panel is open.
    #[must_use]
    pub fn wanted_picture(&self) -> Option<Wanted> {
        let key = self.panel.as_ref()?.avatar.as_ref()?;
        Some((MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
    }

    /// The open panel, or nothing when none is open.
    #[must_use]
    pub fn view(&self, pictures: &Pictures) -> Option<Element<'_, Message>> {
        let panel = self.panel.as_ref()?;
        let picture = self
            .wanted_picture()
            .and_then(|(key, size)| pictures.get(&key, size));
        let quiet = |words: String| {
            text(words)
                .size(look::size::SMALL)
                .color(look::TEXT_2)
                .width(Fill)
                .boxed()
        };
        let mut lines = Column::<Element<'_, Message>>::new()
            .push(disc(panel.room.as_str(), &panel.name, picture, PICTURE))
            .push(
                text(panel.name.to_string())
                    .size(look::size::TITLE)
                    .width(Fill)
                    .boxed(),
            )
            .spacing(10);
        if let Some(topic) = &panel.topic {
            lines = lines.push(
                text(topic.to_string())
                    .size(look::size::BODY)
                    .width(Fill)
                    .boxed(),
            );
        }
        if panel.loading {
            lines = lines.push(quiet("Loading the room…".to_owned()));
        } else if panel.failed {
            lines = lines.push(quiet("The room's details could not be loaded.".to_owned()));
        } else {
            lines = lines.push(quiet(panel.encryption_line().to_owned()));
        }
        if let Some(people) = panel.people_line() {
            lines = lines.push(
                focusable_button(text(people).size(look::size::BODY), Message::OpenMembers)
                    .style(look::secondary)
                    .boxed(),
            );
        }
        lines = lines.push(LeaveArea::opener(panel.room.clone()));
        Some(side::page(
            "Room info".to_owned(),
            "Close room info",
            Message::RoomInfo(RoomInfoMsg::Close),
            lines.boxed(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use iced_test::simulator;
    use photon_api::RoomId;

    use super::*;

    fn panel() -> RoomInfoVm {
        RoomInfoVm {
            room: RoomId::new("!room:example.org"),
            name: Arc::from("General"),
            topic: Some(Arc::from("Plans and lunch")),
            avatar: Some(Arc::from("mxc://example.org/room")),
            encrypted: Some(true),
            people: Some(3),
            direct: false,
            loading: false,
            failed: false,
        }
    }

    fn shows(panel: &RoomInfoVm, words: &str) -> bool {
        let mut area = RoomInfoArea::default();
        area.show(Some(panel));
        area.view(&Pictures::default())
            .is_some_and(|view| simulator(view).find(words).is_ok())
    }

    #[test]
    fn an_open_panel_shows_what_the_room_is() {
        for words in [
            "General",
            "Plans and lunch",
            "3 people",
            panel().encryption_line(),
        ] {
            assert!(shows(&panel(), words), "the panel does not show {words:?}");
        }
    }

    #[test]
    fn a_panel_still_loading_says_nothing_about_encryption() {
        let loading = RoomInfoVm {
            encrypted: None,
            people: None,
            loading: true,
            ..panel()
        };
        assert!(shows(&loading, "Loading the room…"));
        assert!(!shows(&loading, loading.encryption_line()));
    }

    #[test]
    fn a_failed_read_is_said() {
        let failed = RoomInfoVm {
            encrypted: None,
            people: None,
            failed: true,
            ..panel()
        };
        assert!(shows(&failed, "The room's details could not be loaded."));
    }

    #[test]
    fn the_picture_is_wanted_only_while_the_panel_is_open() {
        let mut area = RoomInfoArea::default();
        assert_eq!(area.wanted_picture(), None);
        area.show(Some(&panel()));
        assert_eq!(
            area.wanted_picture().map(|(key, _)| key),
            Some(MediaKey::new(Arc::from("mxc://example.org/room")))
        );
    }
}

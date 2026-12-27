//! The open room's name, on the line over its chat that the room list's button heads.
//!
//! With the room list hidden, or on a phone, nothing else says which room is open. In a wide
//! chat the buttons of the side panel's pages stand on that line too, so that the messages get
//! the height of their row.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Font;
use iced::Widget as _;
use iced::font;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use iced::widget::text::Wrapping;
use photon_api::media::MediaKey;
use photon_api::rooms::RoomRow;

use crate::look;
use crate::media::Pictures;
use crate::room_list::avatar;
use crate::room_list::disc;
use crate::shell::Message;

/// The room's picture, as in the room list.
const DISC: f32 = 20.0;

/// `room`'s picture and name, on one line: a name too long for it is cut off.
pub fn title<'a>(room: &RoomRow, pictures: &Pictures) -> Element<'a, Message> {
    let picture = room
        .avatar
        .as_ref()
        .and_then(|key| avatar(pictures, &MediaKey::new(Arc::clone(key))));
    let name = text(room.name.to_string())
        .size(look::size::BODY)
        .style(look::main_text)
        .font(Font {
            weight: font::Weight::Bold,
            ..Font::DEFAULT
        })
        .wrapping(Wrapping::None);
    row![
        disc(room.id.as_str(), &room.name, picture, DISC),
        container(name).width(Fill).clip(true)
    ]
    .spacing(8)
    .width(Fill)
    .align_y(Center)
    .boxed()
}

//! What stands above the oldest message of a room: its name, what it is about, and a way to
//! invite people. In a room where nothing was said yet it is all there is.

use std::sync::Arc;

use iced::Element;
use iced::Font;
use iced::Widget as _;
use iced::font;
use iced::widget::Column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::media::MediaKey;
use photon_api::rooms::RoomKind;
use photon_api::rooms::RoomRow;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::icons;
use crate::icons::Icon;
use crate::look;
use crate::media::Pictures;
use crate::room_info::RoomInfoMsg;
use crate::room_list::avatar;
use crate::room_list::disc;
use crate::shell::Message;

/// The room's picture.
const DISC: f32 = 48.0;

/// The start of `room`, with its panel a press away if that `can_open`.
pub fn view<'a>(room: &RoomRow, pictures: &Pictures, can_open: bool) -> Element<'a, Message> {
    let bold = Font {
        weight: font::Weight::Bold,
        ..Font::DEFAULT
    };
    let says = if room.kind == RoomKind::Direct {
        tr!("This is the start of your chat with {name}.", name = room.name)
    } else {
        tr!("This is the start of {name}.", name = room.name)
    };
    let picture = room
        .avatar
        .as_ref()
        .and_then(|key| avatar(pictures, &MediaKey::new(Arc::clone(key))));
    let mut lines = Column::<Element<'a, Message>>::new()
        .spacing(6)
        .push(disc(room.id.as_str(), &room.name, picture, DISC))
        .push(text(room.name.to_string()).size(look::size::TITLE).font(bold).style(look::main_text).boxed())
        .push(text(says).size(look::size::BODY).style(look::quiet_text).boxed());
    if let Some(topic) = &room.topic {
        let topic = text(topic.to_string()).size(look::size::BODY).style(look::main_text);
        lines = lines.push(topic.boxed());
    }
    // Only who runs the room is offered it here; the room's panel has it for all who may.
    if can_open && room.kind == RoomKind::Room && room.edit_room.is_some() {
        let face = row![
            icons::tinted(Icon::Users, 16.0, look::quiet),
            text(tr!("Invite people")).size(look::size::BODY)
        ]
        .spacing(8)
        .align_y(iced::Center);
        let invite = focusable_button(face, Message::RoomInfo(RoomInfoMsg::Toggle))
            .padding([6, 12])
            .style(look::secondary);
        lines = lines.push(invite.boxed());
    }
    container(lines).padding([16, 6]).boxed()
}

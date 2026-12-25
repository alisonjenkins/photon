//! The small pictures of the people who have read up to a message.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Row;
use iced::widget::container;
use iced::widget::text;
use iced::widget::tooltip;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::readers::ReadersRow;

use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::room_list::disc;
use crate::shell::Message;

/// A reader's picture across, in logical pixels.
const FACE: f32 = 16.0;

/// How wide the names may grow before they wrap, in logical pixels.
const NAMES_WIDTH: f32 = 280.0;

/// The pictures `readers` needs.
pub fn wanted(readers: &ReadersRow) -> impl Iterator<Item = Wanted> {
    readers
        .shown
        .iter()
        .filter_map(|reader| reader.avatar.as_ref())
        .map(|key| (MediaKey::new(Arc::clone(key)), PictureSize::Avatar))
}

/// The readers' pictures in a row, which name everyone while the pointer rests on them.
#[must_use]
pub fn faces<'a>(readers: &ReadersRow, pictures: &Pictures) -> Element<'a, Message> {
    let mut faces = Row::<Element<'_, Message>>::new()
        .spacing(2)
        .align_y(Center);
    for reader in readers.shown.iter() {
        let picture = reader
            .avatar
            .as_ref()
            .and_then(|key| pictures.get(&MediaKey::new(Arc::clone(key)), PictureSize::Avatar));
        faces = faces.push(disc(reader.user.as_str(), &reader.name, picture, FACE));
    }
    if readers.more > 0 {
        faces = faces.push(
            text(format!("+{}", readers.more))
                .size(look::size::SMALL)
                .style(look::faint_text)
                .boxed(),
        );
    }
    let names = container(text(readers.label.to_string()).size(look::size::SMALL))
        .width(Fit.max(NAMES_WIDTH))
        .padding([4, 8])
        .style(look::raised);
    tooltip(faces, names)
        .position(tooltip::Position::Bottom)
        .gap(4)
        .boxed()
}

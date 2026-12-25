//! The notices over the room list about rooms someone removed the user from (B99).

use iced::Element;
use iced::Widget as _;
use iced::widget::{Column, column, container, text};
use photon_api::RoomId;
use photon_api::removed::RemovedVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// What takes a notice away.
pub const DISMISS: &str = "Got it";

/// The most notices shown at once; the next shows when one is dismissed.
const SHOWN: usize = 3;

/// The notices; nothing while there are none.
#[must_use]
pub fn view(notices: &[RemovedVm]) -> Option<Element<'_, Message>> {
    if notices.is_empty() {
        return None;
    }
    let cards = notices.iter().take(SHOWN).map(card);
    Some(
        Column::new()
            .spacing(6)
            .padding([0, 8])
            .extend(cards)
            .boxed(),
    )
}

fn card(notice: &RemovedVm) -> Element<'_, Message> {
    let mut lines = column![text(notice.line.as_ref()).size(look::size::SMALL)].spacing(4);
    if let Some(reason) = &notice.reason {
        lines = lines.push(
            text(tr!("Reason: {reason}", reason = reason))
                .size(look::size::SMALL)
                .style(look::faint_text)
                .boxed(),
        );
    }
    lines = lines.push(
        focusable_button(
            text(tr(DISMISS)).size(look::size::SMALL),
            Message::DismissRemoved(room_of(notice)),
        )
        .boxed(),
    );
    container(lines)
        .width(iced::Fill)
        .padding(8)
        .style(look::raised)
        .boxed()
}

fn room_of(notice: &RemovedVm) -> RoomId {
    notice.room.clone()
}

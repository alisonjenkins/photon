//! The menu of a room in the list: mark it read or unread, keep it as a favourite or low
//! priority, mute it, copy a link to it, or leave it (parity rows R5 and R7).
//!
//! A right click on the room's row opens it, and so does the Menu key or Shift+F10 while the
//! row holds the keyboard focus. It floats under the row, so opening it moves nothing. What is
//! open and what it offers is the core's ([`photon_api::room_menu::RoomMenuApi`]).

use iced::Element;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::container;
use iced::widget::popover;
use iced::widget::popover::Position;
use iced::widget::text;
use photon_api::RoomId;
use photon_api::room_menu::RoomMenuVm;
use photon_api::room_menu::RoomTag;
use photon_api::room_menu::Snooze;

use crate::focusable_button::focusable_button;
use crate::leave::LeaveMsg;
use crate::look;
use crate::shell::Message;

/// What the room menu reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoomMenuMsg {
    /// Archive its room, or bring it back.
    Archive(bool),
    /// Close the menu.
    Close,
    /// Copy a link to its room.
    CopyLink(RoomId),
    /// Close its room, which is the open one.
    CloseRoom,
    /// Mark the open room read, whichever room the menu is for.
    MarkOpenRead,
    /// Mark its room read.
    MarkRead,
    /// Mark its room unread.
    MarkUnread,
    /// Mute its room, or let it notify again.
    Mute(bool),
    /// Open the menu of a room, with the pointer.
    Open(RoomId),
    /// Open the menu of a room with the keyboard, which moves into it.
    OpenByKey(RoomId),
    /// A request the menu made ended; the core has published how.
    Marked,
    /// Hold back notifications about its messages for a while, or no longer.
    Snooze(Option<Snooze>),
    /// Keep its room under a tag.
    Tag(RoomTag),
}

/// The menu's first line, which takes the focus when a key opens the menu.
pub const FIRST_LINE: &str = "room-menu-first";

pub const MARK_READ: &str = "Mark as read";
pub const MARK_UNREAD: &str = "Mark as unread";
pub const FAVOURITE: &str = "Add to favourites";
pub const NOT_FAVOURITE: &str = "Remove from favourites";
pub const LOW_PRIORITY: &str = "Make low priority";
pub const NOT_LOW_PRIORITY: &str = "Remove from low priority";
pub const ARCHIVE: &str = "Archive until a new message";
pub const UNARCHIVE: &str = "Bring back from the archive";
pub const SNOOZE_HOUR: &str = "Mute for 1 hour";
pub const SNOOZE_EIGHT_HOURS: &str = "Mute for 8 hours";
pub const MUTE: &str = "Mute room";
pub const UNMUTE: &str = "Unmute room";
pub const COPY_LINK: &str = "Copy link to room";
pub const CLOSE_ROOM: &str = "Close room";
pub const LEAVE: &str = "Leave room";

/// The line that ends a snooze, naming when it ends by itself.
#[must_use]
pub fn unsnooze(until: &str) -> String {
    format!("Unmute (until {until})")
}

/// The name the row of `room` takes the keyboard focus by.
#[must_use]
pub fn row_id(room: &RoomId) -> String {
    format!("room-row-{room}")
}

/// `row`, the row of `room`, with the menu under it while `menu` is that room's, and `open` while the room
/// is the one on screen. The row keeps
/// its place in the widget tree either way, and with it its focus.
pub(crate) fn under<'a>(
    row: Element<'a, Message>,
    room: &RoomId,
    menu: Option<&RoomMenuVm>,
    open: bool,
) -> Element<'a, Message> {
    let card = menu.filter(|menu| menu.room == *room).map(|menu| card(menu, open));
    popover(row, card)
        .position(Position::Bottom)
        .gap(2)
        .on_close(Message::RoomMenu(RoomMenuMsg::Close))
        .boxed()
}

fn card<'a>(menu: &RoomMenuVm, open: bool) -> Element<'a, Message> {
    let (mark, marked) = if menu.unread {
        (MARK_READ, RoomMenuMsg::MarkRead)
    } else {
        (MARK_UNREAD, RoomMenuMsg::MarkUnread)
    };
    let (favourite, to_favourite) = if menu.tag == RoomTag::Favourite {
        (NOT_FAVOURITE, RoomTag::None)
    } else {
        (FAVOURITE, RoomTag::Favourite)
    };
    let (low, to_low) = if menu.tag == RoomTag::LowPriority {
        (NOT_LOW_PRIORITY, RoomTag::None)
    } else {
        (LOW_PRIORITY, RoomTag::LowPriority)
    };
    let archive = if menu.archived { UNARCHIVE } else { ARCHIVE };
    let mute = if menu.muted { UNMUTE } else { MUTE };
    let mut lines = Column::new()
        .spacing(2)
        .push(line(mark, Message::RoomMenu(marked)).id(FIRST_LINE).boxed())
        .push(line(favourite, Message::RoomMenu(RoomMenuMsg::Tag(to_favourite))).boxed())
        .push(line(low, Message::RoomMenu(RoomMenuMsg::Tag(to_low))).boxed())
        .push(line(archive, Message::RoomMenu(RoomMenuMsg::Archive(!menu.archived))).boxed());
    // A room that is muted has nothing to hold back.
    if !menu.muted {
        let snooze = |snooze| Message::RoomMenu(RoomMenuMsg::Snooze(snooze));
        lines = match &menu.snoozed {
            Some(until) => lines.push(line(unsnooze(until), snooze(None)).boxed()),
            None => lines
                .push(line(SNOOZE_HOUR, snooze(Some(Snooze::Hour))).boxed())
                .push(line(SNOOZE_EIGHT_HOURS, snooze(Some(Snooze::EightHours))).boxed()),
        };
    }
    lines = lines
        .push(line(mute, Message::RoomMenu(RoomMenuMsg::Mute(!menu.muted))).boxed())
        .push(line(COPY_LINK, Message::RoomMenu(RoomMenuMsg::CopyLink(menu.room.clone()))).boxed())
        .extend(open.then(|| line(CLOSE_ROOM, Message::RoomMenu(RoomMenuMsg::CloseRoom)).boxed()))
        .push(line(LEAVE, Message::Leave(LeaveMsg::Ask(menu.room.clone()))).boxed());
    if let Some(failure) = &menu.failure {
        lines = lines.push(
            container(
                text(failure.to_string())
                    .size(look::size::SMALL)
                    .style(look::alarm_text),
            )
            .padding([5, 10])
            .boxed(),
        );
    }
    container(lines)
        .width(WIDTH)
        .padding(4)
        .style(look::raised)
        .boxed()
}

/// How wide the menu is: its longest line, on one line.
const WIDTH: f32 = 210.0;

fn line<'a>(
    label: impl text::IntoFragment<'a>,
    press: Message,
) -> crate::focusable_button::FocusableButton<'a, Message> {
    focusable_button(text(label).size(look::size::SMALL), press)
        .width(iced::Fill)
        .padding([5, 10])
        .style(look::plain_row)
}

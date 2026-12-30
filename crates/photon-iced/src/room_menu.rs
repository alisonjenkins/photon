//! The menu of a room in the list: mark it read or unread, keep it as a favourite or low
//! priority, mute it, invite people to it, copy a link to it, or leave it (parity rows R5 and
//! R7).
//!
//! A right click on the room's row opens it, and so does the Menu key or Shift+F10 while the
//! row holds the keyboard focus. It floats under the row, so opening it moves nothing. What is
//! open and what it offers is the core's ([`photon_api::room_menu::RoomMenuApi`]).

use iced::Element;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::column;
use iced::widget::container;
use iced::widget::popover;
use iced::widget::popover::Position;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use iced::widget::image::Handle;
use photon_api::RoomId;
use photon_api::links::PermalinkFailed;
use photon_api::media::Picture;
use photon_api::room_menu::RoomMenuVm;
use photon_api::room_menu::RoomMove;
use photon_api::room_menu::RoomTag;
use photon_api::room_menu::Snooze;
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::FocusableButton;
use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::leave::LeaveMsg;
use crate::link_device::code_picture;
use crate::look;
use crate::menu as card_menu;
use crate::shell::Message;

/// What the room menu reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoomMenuMsg {
    /// Archive its room, or bring it back.
    Archive(bool),
    /// Go back from the headings, or the code, to the rest of the menu.
    Back,
    /// Close the menu.
    Close,
    /// The code of a link to this room was made, or why not.
    Code(RoomId, Result<Picture, PermalinkFailed>),
    /// Copy a link to its room.
    CopyLink(RoomId),
    /// Close its room, which is the open one.
    CloseRoom,
    /// Open its room, with the search for someone to invite.
    Invite(RoomId),
    /// Mark the open room read, whichever room the menu is for.
    MarkOpenRead,
    /// Mark its room read.
    MarkRead,
    /// Mark its room unread.
    MarkUnread,
    /// Mute its room, or let it notify again.
    Mute(bool),
    /// Move its room one up or down under its heading.
    Move(RoomMove),
    /// Open the menu of a room, with the pointer.
    Open(RoomId),
    /// Open the menu of a room with the keyboard, which moves into it.
    OpenByKey(RoomId),
    /// A request the menu made ended; the core has published how.
    Marked,
    /// Show a link to its room as a code to scan.
    ShowCode(RoomId),
    /// Hold back notifications about its messages for a while, or no longer.
    Snooze(Option<Snooze>),
    /// The name of a new heading was typed.
    NewSection(String),
    /// Pick a heading of the user's own for its room.
    PickSection,
    /// Put its room under this heading of the user's own, or under none.
    Section(Option<String>),
    /// Keep its room under a tag.
    Tag(RoomTag),
}

/// The menu's first line, which takes the focus when a key opens the menu.
pub const FIRST_LINE: &str = "room-menu-first";

pub const MARK_READ: &str = "Mark as read";
pub const MARK_UNREAD: &str = "Mark as unread";
pub const MOVE_UP: &str = "Move up";
pub const MOVE_DOWN: &str = "Move down";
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
pub const INVITE: &str = "Invite people";
pub const COPY_LINK: &str = "Copy link to room";
pub const SHOW_CODE: &str = "Show QR code of link";
pub const CLOSE_ROOM: &str = "Close room";
pub const LEAVE: &str = "Leave room";

/// The line that ends a snooze, naming when it ends by itself.
#[must_use]
pub fn unsnooze(until: &str) -> String {
    tr!("Unmute (until {until})", until = until)
}

/// The line that opens the headings of the user's own.
pub const OWN_SECTION: &str = "Put under a heading…";
/// What the headings page offers for a room under one.
pub const NO_SECTION: &str = "No heading";
/// The button that makes the heading typed.
pub const ADD_SECTION: &str = "Add";
/// What the code page says under the code.
pub const SCAN: &str = "Scan it with a phone to open or join this room.";
const BACK: &str = "Back";
/// The field for the name of a new heading.
pub const SECTION_FIELD: &str = "room-menu-section";

/// The open menu, and the page of it that shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenMenu {
    pub vm: RoomMenuVm,
    /// While the user picks a heading of their own: the new name typed so far.
    pub section: Option<String>,
    /// While the user looks at the code of a link to the room.
    pub code: Option<RoomCode>,
}

/// A link to the room as a code to scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoomCode {
    Making,
    Ready(Handle),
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
    menu: Option<&'a OpenMenu>,
    open: bool,
) -> Element<'a, Message> {
    let card = menu
        .filter(|menu| menu.vm.room == *room)
        .map(|menu| {
            if let Some(code) = &menu.code {
                return code_page(&menu.vm, code);
            }
            let picking = menu.section.as_ref();
            picking.map_or_else(|| card(&menu.vm, open), |typed| sections(&menu.vm, typed))
        });
    popover(row, card)
        .position(Position::Bottom)
        .gap(2)
        .on_close(Message::RoomMenu(RoomMenuMsg::Close))
        .boxed()
}

fn card<'a>(menu: &RoomMenuVm, open: bool) -> Element<'a, Message> {
    let (mark, marked) = if menu.unread {
        (tr(MARK_READ), RoomMenuMsg::MarkRead)
    } else {
        (tr(MARK_UNREAD), RoomMenuMsg::MarkUnread)
    };
    let (favourite, to_favourite) = if menu.tag == RoomTag::Favourite {
        (tr(NOT_FAVOURITE), RoomTag::None)
    } else {
        (tr(FAVOURITE), RoomTag::Favourite)
    };
    let (low, to_low) = if menu.tag == RoomTag::LowPriority {
        (tr(NOT_LOW_PRIORITY), RoomTag::None)
    } else {
        (tr(LOW_PRIORITY), RoomTag::LowPriority)
    };
    let archive = if menu.archived { tr(UNARCHIVE) } else { tr(ARCHIVE) };
    let mute = if menu.muted { tr(UNMUTE) } else { tr(MUTE) };
    let does = |icon, label: &'static str, message| line(icon, label, Message::RoomMenu(message)).boxed();
    let (mark_icon, mute_icon) = (
        if menu.unread { Icon::MailOpen } else { Icon::Mail },
        if menu.muted { Icon::Bell } else { Icon::BellOff },
    );
    let marks = vec![line(mark_icon, mark, Message::RoomMenu(marked)).id(FIRST_LINE).boxed()];
    let mut places = vec![
        does(Icon::Star, favourite, RoomMenuMsg::Tag(to_favourite)),
        does(Icon::ChevronDown, low, RoomMenuMsg::Tag(to_low)),
        does(Icon::Heading, tr(OWN_SECTION), RoomMenuMsg::PickSection),
        does(Icon::Archive, archive, RoomMenuMsg::Archive(!menu.archived)),
    ];
    if menu.may_move_up {
        places.push(does(Icon::ArrowUp, tr(MOVE_UP), RoomMenuMsg::Move(RoomMove::Up)));
    }
    if menu.may_move_down {
        places.push(does(Icon::ArrowDown, tr(MOVE_DOWN), RoomMenuMsg::Move(RoomMove::Down)));
    }
    let mut notices = Vec::new();
    // A room that is muted has nothing to hold back.
    if !menu.muted {
        if let Some(until) = &menu.snoozed {
            let end = Message::RoomMenu(RoomMenuMsg::Snooze(None));
            notices.push(line(Icon::Bell, unsnooze(until), end).boxed());
        } else {
            let snooze = |time| RoomMenuMsg::Snooze(Some(time));
            notices.push(does(Icon::Clock, tr(SNOOZE_HOUR), snooze(Snooze::Hour)));
            notices.push(does(Icon::Clock, tr(SNOOZE_EIGHT_HOURS), snooze(Snooze::EightHours)));
        }
    }
    notices.push(does(mute_icon, mute, RoomMenuMsg::Mute(!menu.muted)));
    let mut links = Vec::new();
    if menu.may_invite {
        links.push(does(Icon::Plus, tr(INVITE), RoomMenuMsg::Invite(menu.room.clone())));
    }
    links.extend([
        does(Icon::Link, tr(COPY_LINK), RoomMenuMsg::CopyLink(menu.room.clone())),
        does(Icon::QrCode, tr(SHOW_CODE), RoomMenuMsg::ShowCode(menu.room.clone())),
    ]);
    let mut ends = Vec::new();
    if open {
        ends.push(does(Icon::X, tr(CLOSE_ROOM), RoomMenuMsg::CloseRoom));
    }
    let leave = Message::Leave(LeaveMsg::Ask(menu.room.clone()));
    ends.push(pressed(card_menu::face(Icon::LogOut, tr(LEAVE), true), leave).boxed());
    raised(card_menu::grouped([marks, places, notices, links, ends]).boxed(), menu)
}

/// The page with a link to the room as a code.
fn code_page<'a>(menu: &RoomMenuVm, code: &RoomCode) -> Element<'a, Message> {
    let say = |words| {
        container(text(words).size(look::size::SMALL).style(look::quiet_text))
            .padding([5, 10])
            .boxed()
    };
    let lines = Column::new()
        .spacing(2)
        .push(line(Icon::ArrowLeft, tr(BACK), Message::RoomMenu(RoomMenuMsg::Back)).boxed());
    let lines = match code {
        RoomCode::Making => lines.push(say(tr!("Making the code…"))),
        RoomCode::Ready(picture) => lines
            .push(code_picture(picture, CODE_SIZE))
            .push(say(tr(SCAN))),
    };
    raised(lines.boxed(), menu)
}

/// As wide as the menu lets it be.
const CODE_SIZE: f32 = 200.0;

/// The page that picks a heading of the user's own: those there are, and a field for another.
fn sections<'a>(menu: &RoomMenuVm, typed: &'a str) -> Element<'a, Message> {
    let pick = |section| Message::RoomMenu(RoomMenuMsg::Section(section));
    let mut names: Vec<Element<'a, Message>> = Vec::new();
    for name in menu.own_sections.iter() {
        let here = menu.own_section.as_ref() == Some(name);
        let name = name.to_string();
        let row = focusable_button(
            text(name.clone()).size(look::size::SMALL),
            pick(Some(name)),
        );
        names.push(
            row.width(iced::Fill)
                .padding([5, 10])
                .style(if here {
                    look::selected_row
                } else {
                    look::plain_row
                })
                .boxed(),
        );
    }
    if menu.own_section.is_some() {
        names.push(line(Icon::X, tr(NO_SECTION), pick(None)).boxed());
    }
    let add = pick(Some(typed.to_owned()));
    let field = text_input(tr!("New heading"), typed)
        .id(SECTION_FIELD)
        .on_input(|name| Message::RoomMenu(RoomMenuMsg::NewSection(name)))
        .on_submit(add.clone())
        .size(look::size::SMALL)
        .style(look::field);
    let new = row![
        field,
        focusable_button(text(tr(ADD_SECTION)).size(look::size::SMALL), add).padding([5, 10])
    ]
    .spacing(4);
    let lines = Column::new()
        .spacing(2)
        .push(line(Icon::ArrowLeft, tr(BACK), Message::RoomMenu(RoomMenuMsg::Back)).boxed())
        // The menu is no taller than the list, however many headings there are.
        .push(
            scrollable(Column::with_children(names).spacing(2))
                .height(Fit.max(SECTIONS_HEIGHT))
                .boxed(),
        )
        .push(new.boxed());
    raised(lines.boxed(), menu)
}

/// How tall the list of headings grows before it scrolls.
const SECTIONS_HEIGHT: f32 = 160.0;

/// `lines` as the menu's card, with why the last request failed under them.
fn raised<'a>(lines: Element<'a, Message>, menu: &RoomMenuVm) -> Element<'a, Message> {
    let mut lines = column![lines].spacing(2);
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
const WIDTH: f32 = 240.0;

fn line<'a>(
    icon: Icon,
    label: impl text::IntoFragment<'a>,
    press: Message,
) -> FocusableButton<'a, Message> {
    pressed(card_menu::face(icon, label, false), press)
}

fn pressed(face: Element<'_, Message>, press: Message) -> FocusableButton<'_, Message> {
    focusable_button(face, press)
        .width(iced::Fill)
        .padding([5, 10])
        .style(look::plain_row)
}

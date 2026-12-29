//! The room's addresses in the room panel, and whether anyone can find it in the public list.
//!
//! One button opens them; they are read then. Without the power to change them they are words.

use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::row;
use iced::widget::text;
use photon_api::addresses::AddressEdit;
use photon_api::addresses::RoomAddresses;
use photon_api::room_info::RoomInfoVm;
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::panel_row::opening_row;
use crate::room_info::RoomInfoMsg;
use crate::shell::Message;

/// The new address's field.
pub const NEW_FIELD: &str = "room-info-address";

/// Something about the room's addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressesMsg {
    /// Open them, or close them.
    Toggle,
    /// Text typed into the new address.
    Type(String),
    /// Add what was typed.
    Add,
    /// Make this change.
    Change(AddressEdit),
    /// The addresses were read; the panel shows them.
    Read,
    /// An address was added, or not; the panel says which.
    Added(bool),
}

/// The addresses, while they are open.
#[derive(Debug, Default)]
pub struct AddressesArea {
    /// What is typed as the new address, while the addresses are open.
    typed: Option<String>,
}

impl AddressesArea {
    /// Open the addresses, or close them; whether they are open now.
    pub fn toggle(&mut self) -> bool {
        self.typed = match self.typed {
            Some(_) => None,
            None => Some(String::new()),
        };
        self.typed.is_some()
    }

    pub fn type_new(&mut self, typed: String) {
        if let Some(now) = &mut self.typed {
            *now = typed;
        }
    }

    /// The address to add.
    #[must_use]
    pub fn new_address(&self) -> Option<AddressEdit> {
        self.typed.clone().map(AddressEdit::Add)
    }

    /// The button that opens the addresses.
    #[must_use]
    pub fn opener(&self) -> Element<'static, Message> {
        let open = self.typed.is_some();
        opening_row(Icon::Link, tr!("Addresses"), open, send(AddressesMsg::Toggle))
    }

    /// The addresses, while they are open.
    #[must_use]
    pub fn view<'a>(&'a self, panel: &'a RoomInfoVm) -> Vec<Element<'a, Message>> {
        let Some(typed) = &self.typed else {
            return Vec::new();
        };
        let mut lines = Vec::new();
        let now = &panel.addresses;
        if let Some(read) = &now.read {
            let may = panel.may.addresses;
            lines.push(Column::with_children(addresses(read, may)).spacing(6).boxed());
            if may {
                lines.push(new_address(typed, read));
            }
            lines.push(listing(read, may));
        } else if now.busy {
            lines.push(words(tr!("Loading the addresses…")));
        }
        if let Some(failure) = now.failure {
            lines.push(words(failure.to_string()));
        }
        lines
    }
}

/// Each address, the main one first.
fn addresses(read: &RoomAddresses, may: bool) -> Vec<Element<'_, Message>> {
    if read.main.is_none() && read.others.is_empty() {
        return vec![words(tr!("This room has no address."))];
    }
    let main = read.main.iter().map(|address| (address, true));
    let others = read.others.iter().map(|address| (address, false));
    main.chain(others)
        .map(|(address, is_main)| {
            let line = if is_main {
                tr!("{address} (main)", address = address)
            } else {
                address.to_string()
            };
            let line = text(line).size(look::size::BODY).width(Fill).boxed();
            if !may {
                return line;
            }
            let mut buttons = row![].spacing(4);
            if !is_main {
                let edit = AddressEdit::MakeMain(address.clone());
                buttons = buttons.push(small(tr!("Make main"), edit));
            }
            let edit = AddressEdit::Remove(address.clone());
            buttons = buttons.push(small(tr!("Remove address"), edit));
            Column::with_children([line, buttons.boxed()]).boxed()
        })
        .collect()
}

fn new_address<'a>(typed: &'a str, read: &'a RoomAddresses) -> Element<'a, Message> {
    let field = text_input("new-address", typed)
        .named(tr!("New address"))
        .id(NEW_FIELD)
        .on_input(|typed| send(AddressesMsg::Type(typed)))
        .on_submit(send(AddressesMsg::Add))
        .boxed();
    let on = text(tr!("On {server}", server = read.server))
        .size(look::size::SMALL)
        .style(look::quiet_text)
        .width(Fill);
    let add = focusable_button(
        text(tr!("Add address")).size(look::size::SMALL),
        send(AddressesMsg::Add),
    )
    .style(look::secondary);
    Column::new()
        .push(field)
        .push(row![on, add].spacing(8).boxed())
        .spacing(4)
        .boxed()
}

fn listing(read: &RoomAddresses, may: bool) -> Element<'_, Message> {
    let (now, change) = if read.listed {
        (
            tr!("Anyone can find this room in the public room list."),
            tr!("Take it out of the list"),
        )
    } else {
        (
            tr!("This room is not in the public room list."),
            tr!("Put it in the list"),
        )
    };
    let mut lines = vec![words(now)];
    if may {
        lines.push(small(change, AddressEdit::List(!read.listed)));
    }
    Column::with_children(lines).spacing(4).boxed()
}

fn small(label: &'static str, edit: AddressEdit) -> Element<'static, Message> {
    focusable_button(
        text(label).size(look::size::SMALL),
        send(AddressesMsg::Change(edit)),
    )
    .style(look::ghost)
    .boxed()
}

fn words<'a>(words: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(words).size(look::size::SMALL).width(Fill).boxed()
}

const fn send(message: AddressesMsg) -> Message {
    Message::RoomInfo(RoomInfoMsg::Addresses(message))
}

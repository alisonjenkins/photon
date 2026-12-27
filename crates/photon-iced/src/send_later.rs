//! Sending a message later: the card that picks its time, and that shows, sends, takes back
//! or drops those that wait.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::Row;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use photon_api::scheduled::NotScheduled;
use photon_api::scheduled::ScheduledId;
use photon_api::scheduled::ScheduledRow;
use photon_api::scheduled::ScheduledState;
use photon_api::scheduled::ScheduledVm;
use photon_api::scheduled::SendAt;
use photon_api::scheduled::SendChoice;
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::room_list::RoomListArea;
use crate::shell::Message;

/// The composer's button that opens the card.
pub const SEND_LATER: &str = "Send later";

/// The button beside the composer's line that says what waits.
pub const SEE: &str = "See";

/// The field for a time, which takes focus when the card opens.
pub const TIME_FIELD: &str = "send-later-time";

/// The card's title.
pub const TITLE: &str = "Send later";

/// What the card says of who sends it.
pub const HOW: &str =
    "Photon sends it from this device, so it has to be running then. Nothing is sent while it is closed.";

/// Above the messages that wait.
pub const WAITING: &str = "Waiting to be sent";

/// The button that sends one now.
pub const SEND_NOW: &str = "Send now";

/// The button that puts one back in the composer.
pub const EDIT: &str = "Edit";

/// The button that drops one.
pub const DELETE: &str = "Delete";

/// How tall the list grows before it scrolls.
const LIST_HEIGHT: f32 = 300.0;

/// What sending later reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendLaterMsg {
    /// The card, for the shown draft and what waits.
    Open,
    /// Text typed as the time.
    Typed(String),
    /// Send the shown draft then.
    Pick(SendAt),
    /// Writing it down ended.
    Kept(Result<(), NotScheduled>),
    SendNow(ScheduledId),
    Edit(ScheduledId),
    Delete(ScheduledId),
    /// It is time to look for messages that are due.
    Look,
    /// Something about what waits is done, and the core has published how.
    Changed,
    Close,
}

/// The card for what is being written, while it is open.
#[derive(Debug, Default)]
struct Card {
    /// The times to offer; none when there is nothing to send.
    choices: Vec<SendChoice>,
    typed: String,
    refused: Option<NotScheduled>,
}

/// Sending later as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct SendLaterArea {
    card: Option<Card>,
    vm: Arc<ScheduledVm>,
}

const fn send(message: SendLaterMsg) -> Message {
    Message::SendLater(message)
}

fn small<'a>(label: &'static str, message: SendLaterMsg) -> Element<'a, Message> {
    focusable_button(text(label).size(look::size::SMALL), send(message))
        .style(look::secondary)
        .boxed()
}

impl SendLaterArea {
    /// Take what waits from the core.
    pub fn show(&mut self, vm: Arc<ScheduledVm>) {
        self.vm = vm;
    }

    /// Open the card with these times to offer.
    pub fn open(&mut self, choices: Vec<SendChoice>) {
        self.card = Some(Card {
            choices,
            ..Card::default()
        });
    }

    pub fn close(&mut self) {
        self.card = None;
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    pub fn set_typed(&mut self, typed: String) {
        if let Some(card) = &mut self.card {
            card.typed = typed;
            card.refused = None;
        }
    }

    pub const fn refuse(&mut self, why: NotScheduled) {
        if let Some(card) = &mut self.card {
            card.refused = Some(why);
        }
    }

    /// The card, or `None` while it is closed. `rooms` names the rooms.
    #[must_use]
    pub fn card<'a>(&'a self, rooms: &'a RoomListArea) -> Option<Element<'a, Message>> {
        let card = self.card.as_ref()?;
        let mut lines = Column::<Element<'_, Message>>::new().spacing(10);
        lines = lines.push(text(tr(TITLE)).size(20).boxed());
        if !card.choices.is_empty() {
            lines = lines.push(times(TimePicker {
                choices: &card.choices,
                typed: &card.typed,
                field: TIME_FIELD,
                on_type: |typed| send(SendLaterMsg::Typed(typed)),
                on_pick: |at| send(SendLaterMsg::Pick(at)),
            }));
        }
        if let Some(why) = card.refused {
            lines = lines.push(text(why.to_string()).style(text::danger).boxed());
        }
        lines = lines.push(text(tr(HOW)).size(look::size::SMALL).style(look::quiet_text).boxed());
        if !self.vm.rows.is_empty() {
            let mut waiting = Column::<Element<'_, Message>>::new().spacing(12).width(Fill);
            for one in self.vm.rows.iter() {
                let room = rooms.row(&one.room).map(|room| room.name.to_string());
                waiting = waiting.push(message_row(one, room));
            }
            lines = lines
                .push(text(tr(WAITING)).size(look::size::BODY).boxed())
                .push(scrollable(waiting).height(Fit.max(LIST_HEIGHT)).boxed());
        }
        lines = lines.push(
            focusable_button(text(tr!("Close")), send(SendLaterMsg::Close))
                .style(look::ghost)
                .boxed(),
        );
        Some(
            container(lines)
                .padding(16)
                .width(Fit.max(520))
                .style(container::bordered_box)
                .boxed(),
        )
    }
}

/// The times to pick from, and what picking one does.
#[derive(Clone, Copy)]
pub(crate) struct TimePicker<'a> {
    pub choices: &'a [SendChoice],
    /// What is typed in the field for another time.
    pub typed: &'a str,
    /// The field's name, for focus.
    pub field: &'static str,
    pub on_type: fn(String) -> Message,
    pub on_pick: fn(SendAt) -> Message,
}

/// The times to pick from, and the field for another.
pub(crate) fn times(picker: TimePicker<'_>) -> Element<'_, Message> {
    let TimePicker {
        choices,
        typed,
        field,
        on_type,
        on_pick,
    } = picker;
    let mut offered = Row::<Element<'_, Message>>::new().spacing(8);
    for choice in choices {
        offered = offered.push(
            focusable_button(text(choice.label.to_string()), on_pick(choice.at.clone()))
                .style(look::secondary)
                .boxed(),
        );
    }
    let pick = || on_pick(SendAt::Typed(typed.to_owned()));
    column![
        offered.wrap().vertical_spacing(8),
        row![
            text_input(tr!("Or a time: 17:30, or 2026-12-25 09:00"), typed)
                .id(field)
                .on_input(on_type)
                .on_submit(pick())
                .width(Fill),
            focusable_button(text(tr!("Set")), pick()),
        ]
        .spacing(8)
        .align_y(Center),
    ]
    .spacing(10)
    .boxed()
}

fn message_row(one: &ScheduledRow, room: Option<String>) -> Element<'_, Message> {
    let quiet = |line: String| text(line).size(look::size::SMALL).style(look::quiet_text);
    let place = room.unwrap_or_else(|| tr!("A room you are not in").to_owned());
    let mut about = Column::<Element<'_, Message>>::new()
        .spacing(2)
        .width(Fill)
        .push(quiet(format!("{place}, {}", one.when)).boxed())
        .push(text(one.text.to_string()).size(look::size::BODY).boxed());
    if let Some(problem) = one.state.problem() {
        about = about.push(
            text(problem)
                .size(look::size::SMALL)
                .style(text::danger)
                .boxed(),
        );
    }
    if one.state == ScheduledState::Sending {
        return about.push(quiet(tr!("Sending…").to_owned()).boxed()).boxed();
    }
    let buttons = row![
        small(tr(SEND_NOW), SendLaterMsg::SendNow(one.id)),
        small(tr(EDIT), SendLaterMsg::Edit(one.id)),
        small(tr(DELETE), SendLaterMsg::Delete(one.id)),
    ]
    .spacing(8);
    about.push(buttons.boxed()).boxed()
}

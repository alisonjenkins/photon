//! Being reminded of a message: the card that picks when.

use iced::Element;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::reminders::ReminderFailed;
use photon_api::scheduled::SendAt;
use photon_api::scheduled::SendChoice;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::send_later::TimePicker;
use crate::send_later::times;
use crate::shell::Message;

/// The line in a message's menu, and the button in the saved messages, that opens the card.
pub const REMIND_ME: &str = "Remind me…";

/// The card's title.
pub const TITLE: &str = "Remind me of this message";

/// The button that drops the reminder.
pub const FORGET: &str = "No reminder";

/// The field for a time, which takes focus when the card opens.
pub const TIME_FIELD: &str = "remind-time";

/// What the card says of how it is done.
pub const HOW: &str = "The message is saved, and Photon notifies you then. If it is closed at that \
time, it does when it next starts.";

/// What reminders react to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemindMsg {
    /// The card, for this message of the open room or of `room`.
    Open {
        room: Option<RoomId>,
        event: EventId,
    },
    /// Text typed as the time.
    Typed(String),
    Pick(SendAt),
    /// Drop the reminder.
    Forget,
    /// The change ended.
    Kept(Result<(), ReminderFailed>),
    /// It is time to look for reminders that are due.
    Look,
    /// The core has published what became of them.
    Changed,
    Close,
}

/// The message the card is for, while it is open.
#[derive(Debug)]
pub struct Card {
    pub room: RoomId,
    pub event: EventId,
    /// What is set now.
    set: Option<String>,
    choices: Vec<SendChoice>,
    typed: String,
    failed: Option<ReminderFailed>,
}

/// The card as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct RemindArea {
    card: Option<Card>,
}

const fn send(message: RemindMsg) -> Message {
    Message::Remind(message)
}

impl RemindArea {
    /// Open the card for `event` of `room`, which now has the reminder `set`.
    pub fn open(
        &mut self,
        room: RoomId,
        event: EventId,
        set: Option<String>,
        choices: Vec<SendChoice>,
    ) {
        self.card = Some(Card {
            room,
            event,
            set,
            choices,
            typed: String::new(),
            failed: None,
        });
    }

    pub fn close(&mut self) {
        self.card = None;
    }

    /// The open card.
    #[must_use]
    pub const fn opened(&self) -> Option<&Card> {
        self.card.as_ref()
    }

    pub fn set_typed(&mut self, typed: String) {
        if let Some(card) = &mut self.card {
            card.typed = typed;
            card.failed = None;
        }
    }

    pub const fn refuse(&mut self, why: ReminderFailed) {
        if let Some(card) = &mut self.card {
            card.failed = Some(why);
        }
    }

    /// The card, or `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let card = self.card.as_ref()?;
        let small = |line: &'static str| text(line).size(look::size::SMALL).style(look::quiet_text);
        let mut lines = Column::<Element<'_, Message>>::new()
            .spacing(10)
            .push(text(tr(TITLE)).size(20).boxed());
        if let Some(set) = &card.set {
            lines = lines.push(text(&**set).size(look::size::BODY).boxed());
        }
        lines = lines.push(times(TimePicker {
            choices: &card.choices,
            typed: &card.typed,
            field: TIME_FIELD,
            on_type: |typed| send(RemindMsg::Typed(typed)),
            on_pick: |at| send(RemindMsg::Pick(at)),
        }));
        if let Some(why) = card.failed {
            lines = lines.push(text(why.to_string()).style(text::danger).boxed());
        }
        lines = lines.push(small(tr(HOW)).boxed());
        let mut buttons = row![].spacing(8);
        if card.set.is_some() {
            buttons = buttons.push(
                focusable_button(text(tr(FORGET)), send(RemindMsg::Forget)).style(look::secondary),
            );
        }
        let close = focusable_button(text(tr!("Close")), send(RemindMsg::Close)).style(look::ghost);
        Some(
            container(lines.push(buttons.push(close).boxed()))
                .padding(16)
                .width(Fit.max(520))
                .style(container::bordered_box)
                .boxed(),
        )
    }
}

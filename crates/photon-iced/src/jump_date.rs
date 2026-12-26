//! The card that goes to a day in the open room, which the day headings of the timeline open.

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use iced::widget::text_input;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::jump_date::DayNotFound;
use photon_api::jump_date::JumpDay;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// The field for a day, which takes focus when the card opens.
pub const DAY_FIELD: &str = "jump-day";

/// The card's title.
pub const TITLE: &str = "Jump to a day";

/// The line while the homeserver looks.
pub const FINDING: &str = "Looking…";

/// What the card reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JumpDateMsg {
    Open,
    /// Text typed as the day.
    Typed(String),
    /// Go to this day.
    Go(JumpDay),
    /// The search in this room ended.
    Found(RoomId, Result<EventId, DayNotFound>),
    Close,
}

/// How the card stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Card {
    Asking,
    Finding,
    Failed(DayNotFound),
}

/// The card, `None` while it is closed, and the text typed in it.
#[derive(Debug, Default)]
pub struct JumpDateArea {
    card: Option<Card>,
    typed: String,
}

const fn send(message: JumpDateMsg) -> Message {
    Message::JumpDate(message)
}

impl JumpDateArea {
    pub fn open(&mut self) {
        self.card = Some(Card::Asking);
        self.typed.clear();
    }

    pub const fn close(&mut self) {
        self.card = None;
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// Whether a search runs whose answer is still wanted.
    #[must_use]
    pub fn waits(&self) -> bool {
        self.card == Some(Card::Finding)
    }

    pub const fn finding(&mut self) {
        self.card = Some(Card::Finding);
    }

    pub const fn failed(&mut self, why: DayNotFound) {
        self.card = Some(Card::Failed(why));
    }

    pub fn set_typed(&mut self, typed: String) {
        self.typed = typed;
    }

    /// The card, or `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let card = self.card?;
        let day = |label, day| {
            focusable_button(text(label), send(JumpDateMsg::Go(day)))
                .style(look::secondary)
                .boxed()
        };
        let typed = || send(JumpDateMsg::Go(JumpDay::Typed(self.typed.clone())));
        let mut lines = column![
            text(tr(TITLE)).size(20),
            row![
                day(tr!("Yesterday"), JumpDay::Yesterday),
                day(tr!("Last week"), JumpDay::LastWeek),
                day(tr!("Last month"), JumpDay::LastMonth),
                day(tr!("The beginning"), JumpDay::Beginning),
            ]
            .spacing(8),
            row![
                text_input(tr!("A day, such as 2026-12-01"), &self.typed)
                    .id(DAY_FIELD)
                    .on_input(|day| send(JumpDateMsg::Typed(day)))
                    .on_submit(typed())
                    .width(Fill),
                focusable_button(text(tr!("Go")), typed()),
            ]
            .spacing(8)
            .align_y(Center),
        ]
        .spacing(10);
        match card {
            Card::Asking => {}
            Card::Finding => lines = lines.push(text(tr(FINDING)).style(look::quiet_text).boxed()),
            Card::Failed(why) => {
                lines = lines.push(text(why.to_string()).style(text::danger).boxed());
            }
        }
        lines = lines.push(
            focusable_button(text(tr!("Cancel")), send(JumpDateMsg::Close))
                .style(look::ghost)
                .boxed(),
        );
        Some(
            container(lines)
                .padding(16)
                .width(Fit.max(480))
                .style(container::bordered_box)
                .boxed(),
        )
    }
}

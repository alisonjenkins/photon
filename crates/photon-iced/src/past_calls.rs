//! The card of past calls (spec 021 C1): who called, how it ended and a button to call back.
//!
//! The core keeps the list ([`photon_api::call_log::CallLogApi`]); the area holds what it said
//! when the card opened.

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use photon_api::RoomId;
use photon_api::call_log::PastCallVm;
use photon_api::ringing::CallKind;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// The line of the room list that opens the card.
pub const CALLS: &str = "Calls";
/// The button that empties the list.
pub const CLEAR: &str = "Clear list";
/// What the card says without a call to list.
pub const NONE: &str = "Calls you make, take or miss are listed here.";

const LIST_HEIGHT: f32 = 420.0;

/// What the card reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PastCallsMsg {
    Open,
    /// Open the room a call was in.
    Room(RoomId),
    /// Call the room again, the same way.
    Call(RoomId, CallKind),
    Clear,
    Close,
}

/// The card as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct PastCallsArea {
    list: Option<Vec<PastCallVm>>,
}

const fn send(message: PastCallsMsg) -> Message {
    Message::PastCalls(message)
}

impl PastCallsArea {
    /// Open the card on `calls`.
    pub fn open(&mut self, calls: Vec<PastCallVm>) {
        self.list = Some(calls);
    }

    pub fn close(&mut self) {
        self.list = None;
    }

    /// Whether the card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.list.is_some()
    }

    /// The card, or `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let list = self.list.as_ref()?;
        let mut buttons = row![focusable_button(text(tr!("Close")), send(PastCallsMsg::Close))]
            .spacing(8);
        let calls: Element<'_, Message> = if list.is_empty() {
            text(tr(NONE)).style(look::quiet_text).boxed()
        } else {
            buttons = buttons.push(
                focusable_button(text(tr(CLEAR)), send(PastCallsMsg::Clear))
                    .style(look::ghost)
                    .boxed(),
            );
            let rows = list
                .iter()
                .fold(Column::new().spacing(4).width(Fill), |rows, call| {
                    rows.push(call_row(call))
                });
            scrollable(rows).height(Fit.max(LIST_HEIGHT)).spacing(look::space::BESIDE_BAR).boxed()
        };
        let card = column![text(tr(CALLS)).size(20), calls, buttons].spacing(10);
        Some(container(card).padding(16).width(Fit.max(560)).boxed())
    }
}

/// One call: its room, which a click opens, what became of it, when, and the way to call back.
fn call_row(call: &PastCallVm) -> Element<'_, Message> {
    let about = column![
        text(call.room_name.as_ref()).size(look::size::BODY),
        row![
            text(call.line.as_ref())
                .size(look::size::SMALL)
                .style(if call.missed { look::alarm_text } else { look::quiet_text }),
            text(call.when.as_ref())
                .size(look::size::SMALL)
                .style(look::faint_text),
        ]
        .spacing(8),
    ]
    .spacing(2);
    row![
        focusable_button(about, send(PastCallsMsg::Room(call.room.clone())))
            .width(Fill)
            .padding([4, 8])
            .style(look::ghost),
        focusable_button(
            text(tr!("Call")),
            send(PastCallsMsg::Call(call.room.clone(), call.kind)),
        )
        .style(look::secondary),
    ]
    .spacing(10)
    .align_y(Center)
    .boxed()
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use std::sync::Arc;

    use iced_test::simulator;

    use super::*;

    fn press(calls: Vec<PastCallVm>, label: &str) -> Vec<Message> {
        let mut area = PastCallsArea::default();
        area.open(calls);
        let view = area.card().unwrap_or_else(|| panic!("no card is drawn"));
        let mut ui = simulator(view);
        let _ = ui.click(label);
        ui.into_messages().collect()
    }

    #[test]
    fn a_call_is_called_back_the_same_way_or_its_room_opened() {
        let bobs = RoomId::new("!bob:example.org");
        let missed = PastCallVm {
            room: bobs.clone(),
            room_name: Arc::from("Bob"),
            kind: CallKind::Voice,
            line: Arc::from("Missed voice call"),
            missed: true,
            when: Arc::from("14:32"),
        };
        assert_eq!(
            press(vec![missed.clone()], "Call"),
            [send(PastCallsMsg::Call(bobs.clone(), CallKind::Voice))]
        );
        assert_eq!(
            press(vec![missed.clone()], "Bob"),
            [send(PastCallsMsg::Room(bobs))]
        );
        assert_eq!(press(vec![missed], CLEAR), [send(PastCallsMsg::Clear)]);
        assert!(press(Vec::new(), CLEAR).is_empty());
    }
}

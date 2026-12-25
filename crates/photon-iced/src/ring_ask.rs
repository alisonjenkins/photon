//! Asking before a call that rings someone (spec 021 B36), where no device check says so.

use std::sync::Arc;

use iced::Element;
use iced::Fit;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::RoomId;
use photon_api::ringing::CallKind;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// What the card reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RingAskMsg {
    /// Start the call that was asked about.
    Call,
    /// Put the card away without calling.
    Cancel,
}

/// The call that waits for a yes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingCall {
    pub room: RoomId,
    pub kind: CallKind,
    /// Who it rings.
    pub name: Arc<str>,
}

/// The card, while a call waits for a yes.
#[derive(Debug, Default)]
pub struct RingAskArea {
    waiting: Option<WaitingCall>,
}

/// What starting the call does to `name`.
#[must_use]
pub fn rings_line(name: &str) -> String {
    tr!("This rings {name} on all their devices.", name = name)
}

impl RingAskArea {
    pub fn ask(&mut self, call: WaitingCall) {
        self.waiting = Some(call);
    }

    /// Close the card and give back the call it asked about.
    pub const fn take(&mut self) -> Option<WaitingCall> {
        self.waiting.take()
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.waiting.is_some()
    }

    /// The card, or `None` while no call waits.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let call = self.waiting.as_ref()?;
        let button = |label, message| focusable_button(text(label), Message::RingAsk(message));
        let title = match call.kind {
            CallKind::Video => tr!("Start a video call with {name}?", name = call.name),
            CallKind::Voice => tr!("Start a voice call with {name}?", name = call.name),
        };
        let lines = column![
            text(title).size(look::size::TITLE).style(look::main_text),
            text(rings_line(&call.name)).style(look::quiet_text),
            row![
                button(tr!("Call"), RingAskMsg::Call).style(look::primary),
                button(tr!("Cancel"), RingAskMsg::Cancel),
            ]
            .spacing(8),
        ]
        .spacing(12);
        Some(container(lines).padding(16).width(Fit.max(420)).boxed())
    }
}

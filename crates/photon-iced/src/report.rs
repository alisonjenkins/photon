//! The report card: the message, who gets the report, and a field for what is wrong.
//!
//! The area keeps only the text being typed. The core owns the rest
//! ([`photon_api::report::ReportApi`]); this area mirrors and draws it.

use iced::Center;
use iced::Element;
use iced::Fit;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::EventId;
use photon_api::report::ReportState;
use photon_api::report::ReportVm;
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// The field for what is wrong, which takes focus when the card opens.
pub const REASON_FIELD: &str = "report-reason";

/// The card's title.
pub const TITLE: &str = "Report message";

/// Who gets the report.
pub const WHO: &str = "The report goes to whoever runs your homeserver. The person who wrote the \
                       message is not told.";

/// What they cannot do, in an encrypted room.
pub const CANNOT_READ: &str =
    "This room is encrypted, so they cannot read the message. Say what is wrong with it.";

/// The button that sends the report.
pub const SEND: &str = "Send report";

/// The line once the homeserver has it.
pub const SENT: &str = "Reported. Thank you.";

/// What the report card reacts to.
#[derive(Clone, PartialEq, Eq)]
pub enum ReportMsg {
    /// Open the card for this message of the open room.
    Open(EventId),
    /// Text typed as the reason.
    Reason(String),
    Send,
    /// The report ended; the core has published how.
    Ended,
    Close,
}

// What the user writes stays out of logs.
impl std::fmt::Debug for ReportMsg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Open(_) => tr!("Open"),
            Self::Reason(_) => "Reason",
            Self::Send => tr!("Send"),
            Self::Ended => "Ended",
            Self::Close => tr!("Close"),
        })
    }
}

/// The report card as the iced GUI draws it.
#[derive(Default)]
pub struct ReportArea {
    card: Option<ReportVm>,
    reason: String,
}

impl std::fmt::Debug for ReportArea {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReportArea")
            .field("card", &self.card)
            .finish_non_exhaustive()
    }
}

const fn send(message: ReportMsg) -> Message {
    Message::Report(message)
}

impl ReportArea {
    /// Take the core's card: `None` while it is closed.
    pub fn show(&mut self, card: Option<&ReportVm>) {
        self.card = card.cloned();
    }

    /// Whether the card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// Replace the reason typed.
    pub fn set_reason(&mut self, reason: String) {
        self.reason = reason;
    }

    /// The reason typed.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// The card, or `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let card = self.card.as_ref()?;
        let quiet = |line: String| text(line).size(look::size::BODY).style(look::quiet_text);
        let mut lines = column![
            text(tr(TITLE)).size(20),
            quiet(format!("{}: {}", card.sender, card.preview)),
        ]
        .spacing(10);
        let close = |label| {
            focusable_button(text(label), send(ReportMsg::Close))
                .style(look::secondary)
                .boxed()
        };
        if card.state == ReportState::Sent {
            lines = lines.push(text(tr(SENT)).boxed()).push(close(tr!("Done")));
        } else {
            lines = lines.push(quiet(tr(WHO).to_owned()).boxed());
            if card.encrypted {
                lines = lines.push(quiet(tr(CANNOT_READ).to_owned()).boxed());
            }
            lines = lines.push(
                text_input(tr!("What is wrong with it? (optional)"), &self.reason)
                    .id(REASON_FIELD)
                    .on_input(|reason| send(ReportMsg::Reason(reason)))
                    .on_submit(send(ReportMsg::Send))
                    .boxed(),
            );
            if card.state == ReportState::Failed {
                let failed = tr!("Not sent. Check your connection and try again.");
                lines = lines.push(text(failed).style(text::danger).boxed());
            }
            let asks: Element<'_, Message> = if card.state == ReportState::Sending {
                quiet(tr!("Sending…").to_owned()).boxed()
            } else {
                focusable_button(text(tr(SEND)), send(ReportMsg::Send)).boxed()
            };
            lines = lines.push(row![close(tr!("Cancel")), asks].spacing(8).align_y(Center).boxed());
        }
        Some(
            container(lines)
                .padding(16)
                .width(Fit.max(460))
                .style(container::bordered_box)
                .boxed(),
        )
    }
}

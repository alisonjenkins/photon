//! The export card: how far back, which kind of file, and how it goes.
//!
//! The card is the core's ([`photon_api::export::ExportApi`]); this area mirrors and draws it.

use iced::Element;
use iced::Fit;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::RoomId;
use photon_api::export::ExportFormat;
use photon_api::export::ExportRange;
use photon_api::export::ExportState;
use photon_api::export::ExportVm;
use photon_api::export::NOT_ENCRYPTED;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// The button on the room panel that opens the card.
pub const EXPORT_CHAT: &str = "Export chat";
/// Starts it.
pub const EXPORT: &str = "Export";
/// Stops it.
pub const STOP: &str = "Stop";

/// What exporting a chat reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportMsg {
    /// Open the card for a room.
    Open(RoomId),
    Choose(ExportRange, ExportFormat),
    Start,
    /// It ended; the core has published how.
    Ended,
    /// Close the card, and stop the export that runs.
    Close,
}

/// The core's export card as it was last published.
#[derive(Debug, Default)]
pub struct ExportArea {
    card: Option<ExportVm>,
}

impl ExportArea {
    /// Take the core's card: `None` while it is closed.
    pub fn show(&mut self, card: Option<&ExportVm>) {
        self.card = card.cloned();
    }

    /// Whether the card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// The button that opens the card for `room`.
    #[must_use]
    pub fn opener(room: RoomId) -> Element<'static, Message> {
        focusable_button(
            text(tr(EXPORT_CHAT)).size(look::size::BODY),
            Message::Export(ExportMsg::Open(room)),
        )
        .style(look::secondary)
        .boxed()
    }

    /// The card, or `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let card = self.card.as_ref()?;
        let mut lines = column![text(tr!("Export {room}", room = card.name)).size(20).boxed()].spacing(12);
        let button = |label, message, primary| {
            focusable_button(text(label), Message::Export(message))
                .style(if primary {
                    look::primary
                } else {
                    look::secondary
                })
                .boxed()
        };
        match &card.state {
            ExportState::Reading(so_far) => {
                lines = lines
                    .push(text(tr!("Reading the chat… {so_far} messages so far", so_far = so_far)).boxed())
                    .push(button(tr(STOP), ExportMsg::Close, false));
            }
            ExportState::Done(line) => {
                lines = lines
                    .push(text(line.to_string()).boxed())
                    .push(button(tr!("Done"), ExportMsg::Close, true));
            }
            ExportState::Choosing | ExportState::Failed(_) => {
                lines = lines
                    .push(choices(card))
                    .push(text(tr(NOT_ENCRYPTED)).style(look::quiet_text).boxed());
                if let ExportState::Failed(why) = card.state {
                    lines = lines.push(text(why.to_string()).style(text::danger).boxed());
                }
                let buttons = row![
                    button(tr(EXPORT), ExportMsg::Start, true),
                    button(tr!("Cancel"), ExportMsg::Close, false),
                ];
                lines = lines.push(buttons.spacing(8).boxed());
            }
        }
        Some(
            container(lines)
                .padding(16)
                .width(Fit.max(480))
                .style(container::bordered_box)
                .boxed(),
        )
    }
}

/// The ranges, then the formats, with those chosen lit.
fn choices(card: &ExportVm) -> Element<'_, Message> {
    let choice = |label, on, range, format| {
        let choose = Message::Export(ExportMsg::Choose(range, format));
        focusable_button(text(label).size(look::size::BODY), choose)
            .padding([5, 10])
            .style(if on {
                look::selected_row
            } else {
                look::plain_row
            })
            .boxed()
    };
    let ranges = ExportRange::ALL
        .map(|range| choice(range.label(), range == card.range, range, card.format));
    let formats = ExportFormat::ALL
        .map(|format| choice(format.label(), format == card.format, card.range, format));
    column![
        row(ranges).spacing(4).wrap().boxed(),
        row(formats).spacing(4).wrap().boxed(),
    ]
    .spacing(8)
    .boxed()
}

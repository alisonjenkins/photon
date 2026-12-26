//! The card with a message's source: its JSON, with a button that copies it.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Font;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use photon_api::EventId;
use photon_api::source::SourceState;
use photon_api::source::SourceVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// The card's title.
pub const TITLE: &str = "Message source";

/// Above the newest edit of an edited message.
pub const EDITED: &str = "Newest edit";

/// Above the message as first sent, when it was edited.
pub const ORIGINAL: &str = "As first sent";

/// The line when it could not be read.
pub const FAILED: &str = "The source of this message could not be read. The log has details.";

/// How tall the JSON grows before it scrolls.
const HEIGHT: f32 = 480.0;

/// What the card reacts to.
#[derive(Clone, PartialEq, Eq)]
pub enum SourceMsg {
    /// Open the card for this message of the open room.
    Open(EventId),
    /// The source was read; the core has published it.
    Read,
    /// Put this JSON on the clipboard.
    Copy(Arc<str>),
    Close,
}

// What people write stays out of logs.
impl std::fmt::Debug for SourceMsg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Open(_) => tr!("Open"),
            Self::Read => tr!("Read"),
            Self::Copy(_) => tr!("Copy"),
            Self::Close => tr!("Close"),
        })
    }
}

/// The card as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct SourceArea {
    card: Option<SourceVm>,
}

const fn send(message: SourceMsg) -> Message {
    Message::Source(message)
}

impl SourceArea {
    /// Take the core's card: `None` while it is closed.
    pub fn show(&mut self, card: Option<&SourceVm>) {
        self.card = card.cloned();
    }

    /// Whether the card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// The card, or `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let card = self.card.as_ref()?;
        let shown: Element<'_, Message> = match &card.state {
            SourceState::Loading => text(tr!("Loading…")).style(look::quiet_text).boxed(),
            SourceState::Failed => text(tr(FAILED)).style(text::danger).boxed(),
            SourceState::Ready { original, edit } => {
                let mut parts = Column::<Element<'_, Message>>::new().spacing(10).width(Fill);
                if let Some(edit) = edit {
                    parts = parts.push(json(tr(EDITED), edit)).push(json(tr(ORIGINAL), original));
                } else {
                    parts = parts.push(json("", original));
                }
                scrollable(parts).height(Fit.max(HEIGHT)).boxed()
            }
        };
        let lines = column![
            text(tr(TITLE)).size(20),
            shown,
            focusable_button(text(tr!("Done")), send(SourceMsg::Close)),
        ]
        .spacing(10);
        Some(
            container(lines)
                .padding(16)
                .width(Fit.max(640))
                .style(container::bordered_box)
                .boxed(),
        )
    }
}

/// `source` under its `title`, and a button that copies it.
fn json<'a>(title: &'a str, source: &Arc<str>) -> Element<'a, Message> {
    let copy = focusable_button(text(tr!("Copy")), send(SourceMsg::Copy(Arc::clone(source))))
        .style(look::secondary);
    column![
        row![
            text(title).size(look::size::SMALL).style(look::quiet_text).width(Fill),
            copy
        ]
        .align_y(Center),
        text(source.to_string())
            .size(look::size::SMALL)
            .font(Font::MONOSPACE),
    ]
    .spacing(4)
    .boxed()
}

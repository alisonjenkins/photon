//! The card with every version of an edited message.

use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::column;
use iced::widget::container;
use iced::widget::scrollable;
use iced::widget::text;
use photon_api::EventId;
use photon_api::edits::EditsState;
use photon_api::edits::EditsVm;
use photon_api::edits::MessageVersion;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// The card's title.
pub const TITLE: &str = "Edit history";

/// The line when the versions could not be read.
pub const FAILED: &str = "The edits of this message could not be read. The log has details.";

/// In place of what a version said.
pub const UNREADABLE: &str = "This version could not be decrypted.";

/// After the time of the message as first sent.
const FIRST: &str = " (first sent)";

/// How tall the versions grow before they scroll.
const HEIGHT: f32 = 480.0;

/// What the card reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditsMsg {
    /// Open the card for this message of the open room.
    Open(EventId),
    /// The versions were read; the core has published them.
    Read,
    Close,
}

/// The card as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct EditsArea {
    card: Option<EditsVm>,
}

impl EditsArea {
    /// Take the core's card: `None` while it is closed.
    pub fn show(&mut self, card: Option<&EditsVm>) {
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
            EditsState::Loading => text(tr!("Loading…")).style(look::quiet_text).boxed(),
            EditsState::Failed => text(tr(FAILED)).style(text::danger).boxed(),
            EditsState::Ready(versions) => {
                let first = versions.len().saturating_sub(1);
                let mut parts = Column::<Element<'_, Message>>::new().spacing(12).width(Fill);
                for (at, version) in versions.iter().enumerate() {
                    parts = parts.push(drawn(version, at == first));
                }
                scrollable(parts).height(Fit.max(HEIGHT)).boxed()
            }
        };
        let lines = column![
            text(tr(TITLE)).size(20),
            shown,
            focusable_button(text(tr!("Done")), Message::Edits(EditsMsg::Close)),
        ]
        .spacing(10);
        Some(
            container(lines)
                .padding(16)
                .width(Fit.max(520))
                .style(container::bordered_box)
                .boxed(),
        )
    }
}

/// When `version` was written over what it said.
fn drawn(version: &MessageVersion, first: bool) -> Element<'_, Message> {
    let mut when = version.when.to_string();
    if first {
        when.push_str(FIRST);
    }
    let said = version.text.as_ref().map_or_else(
        || text(tr(UNREADABLE)).style(look::faint_text),
        |said| text(said.to_string()),
    );
    column![
        text(when).size(look::size::SMALL).style(look::quiet_text),
        said
    ]
    .spacing(2)
    .boxed()
}

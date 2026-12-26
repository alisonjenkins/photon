//! The question before a link whose words name one site opens another.

use std::sync::Arc;

use iced::Element;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// The card's title.
pub const TITLE: &str = "This link does not go where it says";
/// The button that opens it all the same.
pub const OPEN_ANYWAY: &str = "Open it anyway";
/// The button that leaves it.
pub const LEAVE_IT: &str = "Don't open it";

/// Something about a link that is not what it says.
#[derive(Clone, PartialEq, Eq)]
pub enum LinkWarningMsg {
    /// A press on a link to `href` whose words name the site `says`.
    Ask { href: Arc<str>, says: Arc<str> },
    /// Leave it.
    Close,
    /// Open it all the same.
    Open,
}

// Addresses stay out of logs.
impl std::fmt::Debug for LinkWarningMsg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Ask { .. } => "Ask(..)",
            Self::Close => tr!("Close"),
            Self::Open => tr!("Open"),
        })
    }
}

/// The link asked about: where it goes, and the site its words name.
#[derive(Default)]
pub struct LinkWarning {
    link: Option<(Arc<str>, Arc<str>)>,
}

impl std::fmt::Debug for LinkWarning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkWarning")
            .field("open", &self.is_open())
            .finish()
    }
}

impl LinkWarning {
    /// Ask about the link to `href` whose words name `says`.
    pub fn ask(&mut self, href: Arc<str>, says: Arc<str>) {
        self.link = Some((href, says));
    }

    /// Close the card, and return where the link goes.
    pub fn close(&mut self) -> Option<Arc<str>> {
        self.link.take().map(|(href, _)| href)
    }

    /// Whether the card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.link.is_some()
    }

    /// The card; `None` while nothing is asked.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let (href, says) = self.link.as_ref()?;
        let button = |label, message| focusable_button(text(label), Message::LinkWarning(message));
        let card = column![
            text(tr(TITLE)).size(18),
            text(tr!("It reads {says}, but it opens:", says = says)),
            text(href.to_string()).style(look::accent_text),
            row![
                button(tr(LEAVE_IT), LinkWarningMsg::Close),
                button(tr(OPEN_ANYWAY), LinkWarningMsg::Open).style(look::danger),
            ]
            .spacing(8),
        ]
        .spacing(12);
        Some(container(card).padding(16).width(420).boxed())
    }
}

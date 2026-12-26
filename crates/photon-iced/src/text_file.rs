//! The card with the text of a file in a message.

use std::sync::Arc;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Font;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use photon_api::media::MediaKey;
use photon_api::text_file::can_read;
use photon_api::text_file::TextFileState;
use photon_api::text_file::TextFileVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// The button beside a text file in a message.
pub const READ: &str = "Read";

/// Under a file that is longer than what is shown.
pub const MORE: &str = "This is the start of the file. Save it to read the rest.";

/// The line when the file holds something else than its name says.
pub const NOT_TEXT: &str = "This file is not plain text.";

/// The line when it could not be fetched.
pub const FAILED: &str = "The file could not be fetched. The log has details.";

/// The line for a file with nothing in it.
pub const EMPTY: &str = "The file is empty.";

/// How tall the text grows before it scrolls.
const HEIGHT: f32 = 480.0;

/// What the card reacts to.
#[derive(Clone, PartialEq, Eq)]
pub enum TextFileMsg {
    /// Open the card on this file of the open room.
    Open { key: MediaKey, name: Arc<str> },
    /// The file was read; the core has published it.
    Read,
    /// Put this text on the clipboard.
    Copy(Arc<str>),
    /// Save the whole file, and close the card, which covers the line that says how it went.
    Save,
    Close,
}

// What people write stays out of logs.
impl std::fmt::Debug for TextFileMsg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Open { .. } => tr!("Open"),
            Self::Read => tr!("Read"),
            Self::Copy(_) => tr!("Copy"),
            Self::Save => tr!("Save"),
            Self::Close => tr!("Close"),
        })
    }
}

/// The card as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct TextFileArea {
    card: Option<TextFileVm>,
}

const fn send(message: TextFileMsg) -> Message {
    Message::TextFile(message)
}

/// The name of a file, with a button to read it here if it can be.
#[must_use]
pub fn file_line<'a>(key: &MediaKey, name: &Arc<str>, size: Option<u64>) -> Element<'a, Message> {
    let label = text(name.to_string()).size(12);
    if can_read(name, size) {
        let read = read_button(key, name);
        return row![label, read].spacing(8).align_y(Center).boxed();
    }
    label.boxed()
}

/// The button that reads the file `key`.
fn read_button<'a>(key: &MediaKey, name: &Arc<str>) -> Element<'a, Message> {
    let open = send(TextFileMsg::Open {
        key: key.clone(),
        name: Arc::clone(name),
    });
    focusable_button(text(tr(READ)).size(look::size::SMALL), open)
        .padding([2, 8])
        .style(look::secondary)
        .boxed()
}

impl TextFileArea {
    /// Take the core's card: `None` while it is closed.
    pub fn show(&mut self, card: Option<&TextFileVm>) {
        self.card = card.cloned();
    }

    /// The file the card is about, and its name.
    #[must_use]
    pub fn file(&self) -> Option<(MediaKey, Arc<str>)> {
        let card = self.card.as_ref()?;
        Some((card.key.clone(), Arc::clone(&card.name)))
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
        let quiet = |line: &'static str| text(line).style(look::quiet_text).boxed();
        let mut lines = column![text(card.name.to_string()).size(20).boxed()].spacing(10);
        let mut buttons = row![focusable_button(text(tr!("Done")), send(TextFileMsg::Close)).boxed()].spacing(8);
        lines = match &card.state {
            TextFileState::Loading => lines.push(quiet(tr!("Loading…"))),
            TextFileState::NotText => lines.push(quiet(tr(NOT_TEXT))),
            TextFileState::Failed => lines.push(text(tr(FAILED)).style(text::danger).boxed()),
            TextFileState::Ready { text: shown, .. } if shown.is_empty() => {
                lines.push(quiet(tr(EMPTY)))
            }
            TextFileState::Ready { text: shown, more } => {
                let written = text(shown.to_string())
                    .size(look::size::SMALL)
                    .font(Font::MONOSPACE);
                // Room on the right, so the scroll bar covers no letters.
                let written = container(written)
                    .width(Fill)
                    .padding(iced::Padding::ZERO.right(14));
                let copy = send(TextFileMsg::Copy(Arc::clone(shown)));
                buttons = buttons.push(focusable_button(text(tr!("Copy")), copy).style(look::secondary).boxed());
                lines = lines.push(scrollable(written).height(Fit.max(HEIGHT)).boxed());
                if *more {
                    lines = lines.push(quiet(tr(MORE)));
                }
                lines
            }
        };
        let save = send(TextFileMsg::Save);
        buttons = buttons.push(focusable_button(text(tr!("Save")), save).style(look::secondary).boxed());
        Some(
            container(lines.push(buttons.boxed()))
                .padding(16)
                .width(Fit.max(720))
                .style(container::bordered_box)
                .boxed(),
        )
    }
}

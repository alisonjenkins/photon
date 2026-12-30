//! Picking the screen or window to share, where the desktop has no picker of its own.

use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::scrollable;
use iced::widget::text;
use iced::widget::text::Ellipsis;
use iced::widget::text::Wrapping;
use photon_api::share_picker::ShareChoice;
use photon_api::share_picker::ShareChoiceKind;
use photon_api::share_picker::ShareQuestion;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// The card's title.
pub const TITLE: &str = "Choose what to share";

/// Above the screens.
pub const SCREENS: &str = "Screens";

/// Above the windows.
pub const WINDOWS: &str = "Windows";

/// How tall the list grows before it scrolls.
const MAX_LIST_HEIGHT: f32 = 360.0;

/// What the card reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SharePickerMsg {
    /// Share the choice with this id.
    Choose(String),
    /// Share nothing.
    Cancel,
}

/// The card as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct SharePickerArea {
    question: Option<ShareQuestion>,
}

const fn send(message: SharePickerMsg) -> Message {
    Message::SharePicker(message)
}

fn heading(title: &'static str) -> Element<'static, Message> {
    text(tr(title))
        .size(look::size::CAPTION)
        .style(look::faint_text)
        .boxed()
}

fn line(choice: &ShareChoice) -> Element<'_, Message> {
    let title = text(&*choice.title)
        .size(look::size::BODY)
        .wrapping(Wrapping::None)
        .ellipsis(Ellipsis::End);
    focusable_button(title, send(SharePickerMsg::Choose(choice.id.clone())))
        .width(Fill)
        .padding([6, 10])
        .style(look::plain_row)
        .boxed()
}

impl SharePickerArea {
    /// Show `question`, or close the card when there is none.
    pub fn show(&mut self, question: Option<ShareQuestion>) {
        self.question = question;
    }

    /// The id of the question that is open.
    #[must_use]
    pub fn asked(&self) -> Option<u64> {
        self.question.as_ref().map(|question| question.id)
    }

    /// The card, or `None` while nothing is asked.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let question = self.question.as_ref()?;
        let mut lines = Vec::new();
        for (title, kind) in [
            (SCREENS, ShareChoiceKind::Screen),
            (WINDOWS, ShareChoiceKind::Window),
        ] {
            let mut of_kind = question
                .choices
                .iter()
                .filter(|choice| choice.kind == kind)
                .map(line)
                .peekable();
            if of_kind.peek().is_some() {
                lines.push(heading(title));
                lines.extend(of_kind);
            }
        }
        let list = scrollable(column(lines).spacing(2)).height(Fit.max(MAX_LIST_HEIGHT));
        let cancel =
            focusable_button(text(tr!("Cancel")), send(SharePickerMsg::Cancel)).style(look::ghost);
        Some(
            container(column![text(tr(TITLE)).size(20), list, cancel].spacing(10))
                .width(Fit.max(520))
                .boxed(),
        )
    }
}

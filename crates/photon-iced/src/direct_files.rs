//! The cards over the room list about files handed straight to somebody (spec 021 B78): offers
//! to take, and how far the ones on their way are.

use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::Row;
use iced::widget::container;
use iced::widget::progress_bar;
use iced::widget::text;
use photon_api::direct_files::DirectFileId;
use photon_api::direct_files::DirectFileState;
use photon_api::direct_files::DirectFileVm;
use photon_api::direct_files::SEE_EACH_OTHER;
use photon_api::media::SavedFile;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// Takes the file somebody offers.
pub const ACCEPT_FILE: &str = "Accept";
/// Refuses it.
pub const DECLINE_FILE: &str = "Decline";
/// Stops a file that is not there yet.
pub const STOP_FILE: &str = "Cancel";
/// Takes a card away.
pub const FILE_SEEN: &str = "Got it";
/// Shows the file that arrived.
pub const SHOW_FILE: &str = "Show in folder";

const BAR: u32 = 4;

/// Something on these cards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DirectFileMsg {
    Accept(DirectFileId),
    /// Refuse it, stop it, or take its card away.
    End(DirectFileId),
    /// Show it in its folder.
    Show(SavedFile),
}

/// The cards; nothing while there are no files.
#[must_use]
pub fn view(files: &[DirectFileVm]) -> Option<Element<'_, Message>> {
    if files.is_empty() {
        return None;
    }
    let cards = Column::new().spacing(6).padding([0, 8]);
    Some(cards.extend(files.iter().map(card)).boxed())
}

fn card(file: &DirectFileVm) -> Element<'_, Message> {
    let small = |line| text(line).size(look::size::SMALL);
    let mut lines = Column::<Element<'_, Message>>::new()
        .spacing(6)
        .push(small(file.line()).boxed());
    if file.state == DirectFileState::Offered {
        lines = lines.push(
            small(tr(SEE_EACH_OTHER).to_owned())
                .style(look::faint_text)
                .boxed(),
        );
    }
    if let Some(progress) = file.progress() {
        lines = lines.push(progress_bar(0.0..=1.0, progress).girth(BAR).boxed());
    }
    let button = |label, message| {
        let label = text(label).size(look::size::SMALL);
        focusable_button(label, Message::DirectFile(message))
    };
    let end = || DirectFileMsg::End(file.id.clone());
    let mut buttons = Row::<Element<'_, Message>>::new().spacing(6);
    buttons = match &file.state {
        DirectFileState::Offered => buttons
            .push(
                button(tr(ACCEPT_FILE), DirectFileMsg::Accept(file.id.clone()))
                    .style(look::primary)
                    .boxed(),
            )
            .push(button(tr(DECLINE_FILE), end()).style(look::secondary).boxed()),
        DirectFileState::Waiting | DirectFileState::Connecting | DirectFileState::Moving(_) => {
            buttons.push(button(tr(STOP_FILE), end()).style(look::secondary).boxed())
        }
        DirectFileState::Done(saved) => {
            if let Some(saved) = saved {
                let show = button(tr(SHOW_FILE), DirectFileMsg::Show(saved.clone()));
                buttons = buttons.push(show.style(look::secondary).boxed());
            }
            buttons.push(button(tr(FILE_SEEN), end()).style(look::secondary).boxed())
        }
        DirectFileState::Failed(_) => {
            buttons.push(button(tr(FILE_SEEN), end()).style(look::secondary).boxed())
        }
    };
    container(lines.push(buttons.boxed()))
        .width(Fill)
        .padding(8)
        .style(look::raised)
        .boxed()
}

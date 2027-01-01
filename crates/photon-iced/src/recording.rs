//! Recording the call's sound (spec 021 B8): the control in the call bar, the card that says
//! who will know before it starts, and what the last recording came to.

use iced::Center;
use iced::Element;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::popover;
use iced::widget::row;
use iced::widget::text;
use photon_api::recording::Recording;
use photon_api::recording::RecordingVm;
use photon_text::tr;

use crate::call_bar::BarMenu;
use crate::call_bar::CallBarMsg;
use crate::call_bar::MENU_GAP;
use crate::call_bar::Style;
use crate::call_bar::control;
use crate::call_bar::opener;
use crate::call_bar::worded;
use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;

/// What recording does, said before it starts.
const EXPLAINED: &str = "Everyone in the room is told in the chat. What you hear and what you \
    say go to a file in your Downloads.";

/// The control: it opens the card that starts a recording right above itself, or stops the
/// one that runs. `None` where nothing can be recorded.
pub fn record<'a>(recording: &RecordingVm, open: bool) -> Option<Element<'a, Message>> {
    let (label, press, style) = face(recording)?;
    Some(match recording.recording {
        Recording::On => control(Icon::Record, label, press, style),
        Recording::Starting => worded(Icon::Record, label, press, style),
        Recording::Off | Recording::Saved { .. } | Recording::Failed(_) => {
            let toggle = if open {
                // The click also counts as outside the card, so both close it.
                CallBarMsg::CloseMenu
            } else {
                CallBarMsg::Menu(BarMenu::Recording)
            };
            popover(
                opener(Icon::Record, label, toggle, open),
                open.then(card),
            )
            .position(iced::widget::popover::Position::Top)
            .gap(MENU_GAP)
            .on_close(Message::CallBar(CallBarMsg::CloseMenu))
            .boxed()
        }
    })
}

/// What the control says, does when pressed, and looks like. `None` where nothing can be recorded.
pub fn face(recording: &RecordingVm) -> Option<(&'static str, CallBarMsg, Style)> {
    let stop = CallBarMsg::Record(false);
    recording.offered.then(|| match recording.recording {
        Recording::On => (tr!("Stop recording"), stop, Style::Off),
        Recording::Starting => (tr!("Starting\u{2026}"), stop, Style::Quiet),
        Recording::Off | Recording::Saved { .. } | Recording::Failed(_) => {
            (tr!("Record"), CallBarMsg::Menu(BarMenu::Recording), Style::Quiet)
        }
    })
}

/// What recording does, and the button that starts it.
pub fn card<'a>() -> Element<'a, Message> {
    let start = focusable_button(
        text(tr!("Start recording")).size(look::size::BODY),
        Message::CallBar(CallBarMsg::Record(true)),
    )
    .padding([6, 12])
    .style(look::primary);
    container(column![text(tr(EXPLAINED)).size(look::size::SMALL), start].spacing(8))
        .width(260)
        .padding(12)
        .style(look::raised)
        .boxed()
}

/// What the last recording came to, with a button that puts it away.
pub fn outcome<'a>(recording: &RecordingVm) -> Option<Element<'a, Message>> {
    let words = text(recording.outcome()?).size(look::size::SMALL);
    let words = if matches!(recording.recording, Recording::Failed(_)) {
        words.style(look::alarm_text)
    } else {
        words
    };
    let away = focusable_button(
        text(tr!("OK")).size(look::size::SMALL),
        Message::CallBar(CallBarMsg::ForgetRecording),
    )
    .padding([2, 8])
    .style(look::ghost);
    Some(row![words, away].spacing(8).align_y(Center).boxed())
}

//! The line at the top of the window about a new sign-in to the account (parity row A1).

use iced::Alignment;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Space;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::new_sessions::NewSession;
use photon_api::new_sessions::new_sessions_words;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::sessions::SessionsMsg;
use crate::shell::Message;

/// The button that says the user signed in there.
pub const MINE: &str = "Yes, it was me";
/// The button that opens the list of sessions, where one is signed out.
pub const CHECK: &str = "Check your sessions";

/// The line about `sessions`, or nothing when there are none.
#[must_use]
pub fn line<'a>(sessions: &[NewSession]) -> Element<'a, Message> {
    let Some(words) = new_sessions_words(sessions) else {
        // Holds the line's place, so what is under it keeps its focus when one comes.
        return Space::new().boxed();
    };
    let shown = sessions
        .iter()
        .map(|session| session.device.clone())
        .collect();
    let button = |label, message| {
        focusable_button(
            text(label).size(look::size::SMALL),
            Message::Sessions(message),
        )
        .padding([4, 10])
        .style(look::secondary)
    };
    container(
        row![
            text(words)
                .size(look::size::SMALL)
                .style(look::main_text)
                .width(Fill),
            button(tr(CHECK), SessionsMsg::Open),
            button(tr(MINE), SessionsMsg::Accept(shown)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .style(|theme: &iced::Theme| container::Style {
        background: Some(iced::Background::Color(iced::Color {
            a: 0.22,
            ..look::alarm(theme)
        })),
        border: iced::Border::default().rounded(look::radius::CONTROL),
        ..container::Style::default()
    })
    .boxed()
}

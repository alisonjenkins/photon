//! The dot that says whether someone is there, on their picture or before a status.

use iced::Background;
use iced::Border;
use iced::Element;
use iced::Fill;
use iced::Theme;
use iced::Widget as _;
use iced::widget::Space;
use iced::widget::container;
use iced::widget::stack;
use photon_api::profiles::Presence;

use crate::look;
use crate::shell::Message;

/// The dot across.
const DOT: f32 = 9.0;
/// The ring in the card's colour that parts the dot from the picture under it.
const RING: f32 = 2.0;

/// The dot for `presence`: green, amber and red as everywhere, and a ring for offline, so that
/// it is not told by its colour alone.
#[must_use]
pub fn dot<'a>(presence: Presence) -> Element<'a, Message> {
    container(Space::new())
        .width(DOT)
        .height(DOT)
        .style(move |theme| style(theme, presence))
        .boxed()
}

/// `picture`, `size` across, with the dot for `presence` in its lower right corner.
#[must_use]
pub fn on(picture: Element<'_, Message>, size: f32, presence: Option<Presence>) -> Element<'_, Message> {
    let Some(presence) = presence else {
        return picture;
    };
    let ringed = container(dot(presence)).padding(RING).style(|theme| container::Style {
        background: Some(Background::Color(look::window(theme).background_color)),
        border: Border::default().rounded(DOT),
        ..container::Style::default()
    });
    let corner = container(ringed).align_right(Fill).align_bottom(Fill);
    container(stack![picture, corner]).width(size).height(size).boxed()
}

fn style(theme: &Theme, presence: Presence) -> container::Style {
    let round = Border::default().rounded(DOT / 2.0);
    let filled = |color| container::Style {
        background: Some(Background::Color(color)),
        border: round,
        ..container::Style::default()
    };
    match presence {
        Presence::Online => filled(look::live(theme)),
        Presence::Away => filled(theme.palette().warning.base.color),
        Presence::DoNotDisturb => filled(look::alarm(theme)),
        Presence::Offline => container::Style {
            border: Border {
                color: look::faint(theme),
                width: 2.0,
                ..round
            },
            ..container::Style::default()
        },
    }
}

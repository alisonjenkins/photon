//! The mark beside a message that may not be from who it says, or was not private.

use iced::Element;
use iced::Widget as _;
use iced::widget::container;
use iced::widget::text;
use iced::widget::tooltip;
use photon_api::timeline::TrustIssue;

use crate::look;
use crate::shell::Message;

/// How wide the explanation may grow before it wraps, in logical pixels.
const WHY_WIDTH: f32 = 280.0;

/// The mark's words: a warning sign goes before what is a warning.
#[must_use]
pub fn words(issue: TrustIssue) -> String {
    if issue.is_warning() {
        format!("⚠ {}", issue.label())
    } else {
        issue.label().to_owned()
    }
}

/// The mark, which explains itself while the pointer rests on it.
pub fn mark<'a>(issue: TrustIssue) -> Element<'a, Message> {
    let style = if issue.is_warning() {
        look::alarm_text
    } else {
        look::faint_text
    };
    let why = container(text(issue.why()).size(look::size::SMALL))
        .width(iced::Fit.max(WHY_WIDTH))
        .padding([4, 8])
        .style(look::raised);
    tooltip(
        text(words(issue)).size(look::size::SMALL).style(style),
        why,
    )
    .position(tooltip::Position::Bottom)
    .gap(4)
    .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warning_has_a_sign_and_a_quiet_mark_has_none() {
        assert_eq!(words(TrustIssue::UnsignedDevice), "⚠ Unverified device");
        assert_eq!(words(TrustIssue::KeySource), "Sender not confirmed");
    }
}

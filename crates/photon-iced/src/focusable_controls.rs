//! A checkbox, a toggler and a radio option Tab can reach.
//!
//! Like iced buttons, these never tell iced's focus operations they exist (spec 016,
//! research R19). Each one here sits in the same focus wrapper as
//! [`focusable_button`](crate::focusable_button::focusable_button): Enter or Space while it
//! holds focus sends what a click would.

use iced::Element;
use iced::widget::{checkbox, radio, toggler};
use photon_platform::screen_reader::Role;

use crate::focusable_button::ring;

/// A labelled checkbox that sends `on_toggle` with the new state when clicked, or on Enter or
/// Space while it holds focus.
pub fn focusable_checkbox<'a, Message: Clone + 'a>(
    label: impl Into<String>,
    is_checked: bool,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    let label = label.into();
    let flipped = on_toggle(!is_checked);
    #[expect(
        clippy::disallowed_methods,
        reason = "a raw iced checkbox, built inside its focus wrapper"
    )]
    let control = checkbox(is_checked)
        .label(label.clone())
        .on_toggle(on_toggle);
    ring(control, flipped, Role::Tick(is_checked), label)
}

/// A checkbox like [`focusable_checkbox`] with no words of its own.
///
/// What it ticks is beside it. A screen reader calls it `name`.
pub fn bare_checkbox<'a, Message: Clone + 'a>(
    name: impl Into<String>,
    is_checked: bool,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    let flipped = on_toggle(!is_checked);
    #[expect(
        clippy::disallowed_methods,
        reason = "a raw iced checkbox, built inside its focus wrapper"
    )]
    let control = checkbox(is_checked).on_toggle(on_toggle);
    ring(control, flipped, Role::Tick(is_checked), name.into())
}

/// A toggler with no words of its own, as what it switches is beside it.
///
/// It sends `on_toggle` with the new state when clicked, or on Enter or Space while it holds
/// focus. A screen reader calls it `name`.
pub fn focusable_toggler<'a, Message: Clone + 'a>(
    name: impl Into<String>,
    is_on: bool,
    on_toggle: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    let flipped = on_toggle(!is_on);
    #[expect(
        clippy::disallowed_methods,
        reason = "a raw iced toggler, built inside its focus wrapper"
    )]
    let control = toggler(is_on)
        .size(18)
        .on_toggle(on_toggle);
    ring(control, flipped, Role::Switch(is_on), name.into())
}

/// One radio option, its own Tab stop, that sends `on_select(value)` when clicked, or on Enter
/// or Space while it holds focus.
pub fn focusable_radio<'a, Message: Clone + 'a, V: Copy + Eq + 'a>(
    label: impl Into<String>,
    value: V,
    selected: Option<V>,
    on_select: impl Fn(V) -> Message,
) -> Element<'a, Message> {
    let label = label.into();
    let chosen = on_select(value);
    #[expect(
        clippy::disallowed_methods,
        reason = "a raw iced radio, built inside its focus wrapper"
    )]
    let control = radio(label.clone(), value, selected, |_| chosen.clone())
        .size(14)
        .spacing(6)
        .text_size(crate::look::size::BODY);
    ring(control, chosen, Role::Choice(selected == Some(value)), label)
}

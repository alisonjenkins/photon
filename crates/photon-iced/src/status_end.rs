//! When one's own status goes away: a line on one's card, and the choice in its editor (B113).

use iced::Element;
use iced::Widget as _;
use iced::widget::{column, row, text};
use photon_api::status_end::StatusEnd;
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::profile::ProfileMsg;
use crate::shell::Message;

/// The hint of the day's field.
const DAY: &str = "2027-01-04";

/// The choice of when the status being written goes away. `picked` is the one made so far, and
/// `now` when the status there now goes, in words.
pub fn picker<'a>(picked: &'a StatusEnd, now: Option<&'a str>) -> Element<'a, Message> {
    let buttons = StatusEnd::OFFERED
        .into_iter()
        .fold(row![].spacing(6), |buttons, end| {
            let same = std::mem::discriminant(&end) == std::mem::discriminant(picked);
            buttons.push(focusable_button(
                text(end.picker_label(same)).size(12),
                Message::Profile(ProfileMsg::StatusEnds(end)),
            ))
        });
    let mut choice = column![text(tr!("Clear the status")).size(14)].spacing(4);
    if let (StatusEnd::Kept, Some(now)) = (picked, now) {
        choice = choice.push(text(line(now)).size(12).boxed());
    }
    choice = choice.push(buttons.wrap().boxed());
    if let StatusEnd::BackOn(day) = picked {
        choice = choice.push(
            text_input(DAY, day)
                .on_input(|day| Message::Profile(ProfileMsg::StatusEnds(StatusEnd::BackOn(day))))
                .on_submit(Message::Profile(ProfileMsg::Save))
                .boxed(),
        );
    }
    choice.boxed()
}

/// What says when the status goes away.
pub fn line(when: &str) -> String {
    tr!("Clears {when}", when = when)
}

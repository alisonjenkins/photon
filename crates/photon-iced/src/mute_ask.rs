//! Being asked to mute (spec 021 B9): a card right above the microphone's control that says who
//! asks. It stays until the user mutes or sends it away.

use iced::Element;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::popover;
use iced::widget::row;
use iced::widget::text;
use photon_api::UserId;
use photon_text::tr;

use crate::call_bar::CallBarMsg;
use crate::call_bar::MENU_GAP;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;
use crate::tile_chrome::fallback_name;

/// `microphone`, with who is `asking` above it when anybody is.
pub fn over<'a>(microphone: Element<'a, Message>, asking: &[UserId]) -> Element<'a, Message> {
    popover(microphone, words(asking).map(card))
        .position(popover::Position::Top)
        .gap(MENU_GAP)
        .boxed()
}

/// Who asks, in one line; `None` when nobody does.
fn words(asking: &[UserId]) -> Option<String> {
    let (first, rest) = asking.split_first()?;
    let first = fallback_name(first);
    Some(match rest {
        [] => tr!("{first} asks you to mute.", first = first),
        [second] => tr!("{first} and {second} ask you to mute.", first = first, second = fallback_name(second)),
        more => tr!("{first} and {count} others ask you to mute.", first = first, count = more.len()),
    })
}

fn card<'a>(words: String) -> Element<'a, Message> {
    let press = |label, message| {
        focusable_button(
            text(label).size(look::size::SMALL),
            Message::CallBar(message),
        )
        .padding([4, 10])
    };
    let buttons = row![
        press(tr!("Mute me"), CallBarMsg::ToggleMicrophone).style(look::primary),
        press(tr!("Not now"), CallBarMsg::DismissMuteAsk).style(look::ghost),
    ]
    .spacing(8);
    container(column![text(words).size(look::size::BODY), buttons].spacing(8))
        .padding(10)
        .style(look::raised)
        .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_names_one_or_two_people_and_counts_more() {
        let people: Vec<_> = ["@amy:x", "@bob:x", "@cat:x"].map(UserId::new).into();
        assert_eq!(words(&[]), None);
        let line = |count: usize| words(people.get(..count)?);
        assert_eq!(line(1).as_deref(), Some("amy asks you to mute."));
        assert_eq!(line(2).as_deref(), Some("amy and bob ask you to mute."));
        assert_eq!(line(3).as_deref(), Some("amy and 2 others ask you to mute."));
    }
}

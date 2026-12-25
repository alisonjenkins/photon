//! The line over the composer that says whose identity changed, with what to do about it
//! (spec 021 S6, parity row A4).

use iced::Alignment;
use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Space;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::text;
use photon_api::RoomId;
use photon_api::encryption::ChangedIdentities;
use photon_api::encryption::ChangedIdentity;
use photon_text::tr;
use photon_text::trn;

use crate::encryption::EncryptionMsg;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// The button that starts verifying the person.
pub const VERIFY: &str = "Verify";
/// The button that accepts the new identity of someone never verified.
pub const ACCEPT: &str = "OK";
/// The same for someone who had been verified.
pub const WITHDRAW: &str = "Withdraw verification";

/// The line for the first person in `changed`, if those are the people of `open`. The next one
/// follows once this one is settled.
#[must_use]
pub fn line<'a>(changed: &ChangedIdentities, open: Option<&RoomId>) -> Element<'a, Message> {
    let here = open.is_some() && changed.room.as_ref() == open;
    let Some(person) = changed.people.first().filter(|_| here) else {
        // Holds the line's place, so the composer under it keeps its focus when one comes.
        return Space::new().boxed();
    };
    let accept = if person.was_verified { tr(WITHDRAW) } else { tr(ACCEPT) };
    let button = |label, message: fn(photon_api::UserId) -> EncryptionMsg| {
        focusable_button(
            text(label).size(look::size::SMALL),
            Message::Encryption(message(person.user.clone())),
        )
        .padding([4, 10])
        .style(look::secondary)
    };
    let words = column![
        text(words(person, changed.people.len()))
            .size(look::size::SMALL)
            .style(if person.was_verified {
                look::alarm_text
            } else {
                look::quiet_text
            }),
    ]
    .extend(changed.error.as_ref().map(|error| {
        text(error.to_string())
            .size(look::size::SMALL)
            .style(look::alarm_text)
            .boxed()
    }));
    container(
        row![
            words.width(Fill),
            button(tr(VERIFY), EncryptionMsg::VerifyChanged),
            button(accept, EncryptionMsg::AcceptIdentity),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([6, 12])
    .boxed()
}

/// What the line says about `person`, the first of `people`.
fn words(person: &ChangedIdentity, people: usize) -> String {
    match people.saturating_sub(1) {
        0 => person.words(),
        more => {
            let others = trn!(
                more,
                tr!("One other person's has changed too."),
                "{n} other people's have changed too."
            );
            format!("{} {others}", person.words())
        }
    }
}

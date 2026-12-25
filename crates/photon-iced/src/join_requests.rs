//! The people who ask to join the room, in the room panel, with Let in and Refuse.

use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::row;
use iced::widget::text;
use photon_api::join_requests::Answer;
use photon_api::join_requests::JoinRequest;
use photon_api::room_info::RoomInfoVm;
use photon_text::tr;
use photon_text::trn;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::Pictures;
use crate::room_info::RoomInfoMsg;
use crate::room_list::disc;
use crate::shell::Message;

/// Someone's picture across.
const PICTURE: f32 = 28.0;

/// Everyone who asks, each with the answers this account can give; nothing when nobody does.
pub fn lines<'a>(panel: &'a RoomInfoVm, pictures: &Pictures) -> Vec<Element<'a, Message>> {
    let asking = &panel.requests;
    let mut lines = Vec::new();
    if !asking.people.is_empty() {
        lines.push(small(heading(asking.people.len())));
    }
    lines.extend(
        asking
            .people
            .iter()
            .map(|person| person_lines(person, panel, pictures)),
    );
    if asking.failed {
        lines.push(small(
            tr!("The request could not be answered. The log has details.").to_owned(),
        ));
    }
    lines
}

fn heading(people: usize) -> String {
    trn!(people, tr!("1 person asks to join"), "{n} people ask to join")
}

fn person_lines<'a>(
    person: &'a JoinRequest,
    panel: &RoomInfoVm,
    pictures: &Pictures,
) -> Element<'a, Message> {
    let picture = crate::media::avatar_key(person.avatar.as_ref())
        .and_then(|(key, size)| pictures.get(&key, size));
    // The id tells apart two people of one name.
    let mut about = Column::<Element<'a, Message>>::new()
        .push(
            text(person.name.to_string())
                .size(look::size::BODY)
                .width(Fill)
                .boxed(),
        )
        .push(quiet(person.user.to_string()));
    if let Some(reason) = &person.reason {
        about = about.push(small(format!("“{reason}”")));
    }
    let asking = &panel.requests;
    if asking.answering.as_ref() == Some(&person.user) {
        about = about.push(quiet(tr!("Answering…").to_owned()));
    } else if asking.answering.is_none() {
        let answer = |label, answer| {
            focusable_button(
                text(label).size(look::size::SMALL),
                Message::RoomInfo(RoomInfoMsg::Answer(person.user.clone(), answer)),
            )
        };
        let mut buttons = row![].spacing(8);
        if panel.may_invite {
            buttons = buttons.push(answer(tr!("Let in"), Answer::LetIn).style(look::primary).boxed());
        }
        if asking.may_refuse {
            buttons = buttons.push(answer(tr!("Refuse"), Answer::Refuse).style(look::ghost).boxed());
        }
        about = about.push(buttons.boxed());
    }
    row![
        disc(person.user.as_str(), &person.name, picture, PICTURE),
        about.spacing(4)
    ]
    .spacing(8)
    .boxed()
}

fn small<'a>(words: String) -> Element<'a, Message> {
    text(words).size(look::size::SMALL).width(Fill).boxed()
}

fn quiet<'a>(words: String) -> Element<'a, Message> {
    text(words)
        .size(look::size::SMALL)
        .style(look::quiet_text)
        .width(Fill)
        .boxed()
}

//! The calls that ring: a card each, at the top right over everything else, with Join and
//! Decline (spec 021 T010).
//!
//! The cards are not modal: what the user was doing keeps working under them.

use std::sync::Arc;

use iced::Element;
use iced::Fill;
use iced::Widget as _;
use iced::alignment::Horizontal;
use iced::alignment::Vertical;
use iced::widget::Space;
use iced::widget::column;
use iced::widget::container;
use iced::widget::opaque;
use iced::widget::row;
use iced::widget::stack;
use iced::widget::text;
use photon_api::frontend::RingingView;
use photon_api::media::MediaKey;
use photon_api::media::PictureSize;
use photon_api::ringing::IncomingCallVm;
use photon_api::ringing::OutgoingCallVm;
use photon_api::ringing::RingingVm;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::room_list::disc;
use crate::shell::Message;

const CARD_WIDTH: f32 = 300.0;
const FACE: f32 = 40.0;

/// The calls that ring, as the core last showed them.
#[derive(Debug, Default)]
pub struct RingingArea {
    shown: RingingVm,
    /// How the call the user started stands.
    outgoing: Option<OutgoingCallVm>,
}

impl RingingView for RingingArea {
    fn show_ringing(&mut self, ringing: &RingingVm) {
        self.shown.clone_from(ringing);
    }

    fn show_outgoing(&mut self, call: Option<&OutgoingCallVm>) {
        self.outgoing = call.cloned();
    }
}

impl RingingArea {
    /// The callers' pictures.
    pub fn wanted_pictures(&self) -> impl Iterator<Item = Wanted> {
        self.shown
            .calls
            .iter()
            .filter_map(face_key)
            .map(|key| (key, PictureSize::Avatar))
    }

    /// The call the user started and waits in alone.
    #[must_use]
    pub const fn outgoing(&self) -> Option<&OutgoingCallVm> {
        self.outgoing.as_ref()
    }

    /// `base` with the cards over it. The two always share one stack, so a call that starts to
    /// ring leaves the focus, scroll and text under it as they are.
    #[must_use]
    pub fn over<'a>(
        &self,
        base: Element<'a, Message>,
        pictures: &Pictures,
    ) -> Element<'a, Message> {
        let cards: Element<'a, Message> = if self.shown.calls.is_empty() {
            Space::new().boxed()
        } else {
            let cards = self.shown.calls.iter().map(|call| card(call, pictures));
            container(column(cards).spacing(8))
                .width(Fill)
                .height(Fill)
                .align_x(Horizontal::Right)
                .align_y(Vertical::Top)
                .padding(16)
                .boxed()
        };
        stack![base, cards].boxed()
    }
}

fn face_key(call: &IncomingCallVm) -> Option<MediaKey> {
    call.caller_avatar
        .as_ref()
        .map(|key| MediaKey::new(Arc::clone(key)))
}

/// Who calls, what kind of call it is, and the two answers.
fn card<'a>(call: &IncomingCallVm, pictures: &Pictures) -> Element<'a, Message> {
    let picture = face_key(call).and_then(|key| pictures.get(&key, PictureSize::Avatar));
    let who = row![
        disc(call.caller.as_str(), &call.caller_name, picture, FACE),
        column![
            text(call.caller_name.to_string())
                .size(look::size::TITLE)
                .color(look::TEXT),
            text(call.kind.incoming())
                .size(look::size::SMALL)
                .color(look::TEXT_2),
        ]
        .spacing(2),
    ]
    .spacing(12)
    .align_y(Vertical::Center);
    let answers = row![
        focusable_button(
            text("Join").width(Fill).align_x(Horizontal::Center),
            Message::AnswerCall(call.room.clone(), call.kind),
        )
        .width(Fill)
        .style(look::primary),
        focusable_button(
            text("Decline").width(Fill).align_x(Horizontal::Center),
            Message::DeclineCall(call.room.clone()),
        )
        .width(Fill)
        .style(look::danger),
    ]
    .spacing(8);
    opaque(
        container(column![who, answers].spacing(12))
            .width(CARD_WIDTH)
            .padding(16)
            .style(look::raised),
    )
    .boxed()
}

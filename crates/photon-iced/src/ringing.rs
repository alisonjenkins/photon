//! The calls that ring: a card each, at the top right over everything else, with Join and
//! Decline (spec 021 T010), and one for the call Photon closed in, with Rejoin and Not now.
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
use photon_api::ringing::CutOffCallVm;
use photon_api::ringing::IncomingCallVm;
use photon_api::ringing::OutgoingCallVm;
use photon_api::ringing::RingingVm;
use photon_text::tr;
use photon_text::trn;

use crate::focusable_button::FocusableButton;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::media::Pictures;
use crate::media::Wanted;
use crate::room_list::disc;
use crate::shell::Message;

const CARD_WIDTH: f32 = 300.0;
const FACE: f32 = 40.0;
/// Goes back into the call Photon closed in.
pub const REJOIN: &str = "Rejoin";
const NOT_NOW: &str = "Not now";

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
    #[must_use]
    pub fn is_ringing(&self) -> bool {
        !self.shown.calls.is_empty()
    }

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
        let nothing = self.shown.calls.is_empty() && self.shown.cut_off.is_none();
        let cards: Element<'a, Message> = if nothing {
            Space::new().boxed()
        } else {
            let calls = self.shown.calls.iter().map(|call| card(call, pictures));
            let cards = calls.chain(self.shown.cut_off.as_ref().map(cut_off_card));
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
                .style(look::main_text),
            text(call.kind.incoming())
                .size(look::size::SMALL)
                .style(look::quiet_text),
        ]
        .spacing(2),
    ]
    .spacing(12)
    .align_y(Vertical::Center);
    let answers = row![
        answer(tr!("Join"), Message::AnswerCall(call.room.clone(), call.kind)).style(look::primary),
        answer(tr!("Decline"), Message::DeclineCall(call.room.clone())).style(look::danger),
    ]
    .spacing(8);
    raised(who.boxed(), answers.boxed())
}

/// The call Photon closed in, who is still there, and the way back.
fn cut_off_card<'a>(call: &CutOffCallVm) -> Element<'a, Message> {
    let still_in = trn!(
        call.others,
        tr!("1 person is still in the call you were in."),
        "{n} people are still in the call you were in."
    );
    let what = column![
        text(call.room_name.to_string())
            .size(look::size::TITLE)
            .style(look::main_text),
        text(still_in).size(look::size::SMALL).style(look::quiet_text),
    ]
    .spacing(2);
    let answers = row![
        answer(tr(REJOIN), Message::AnswerCall(call.room.clone(), call.kind)).style(look::primary),
        answer(tr(NOT_NOW), Message::DismissCutOffCall).style(look::secondary),
    ]
    .spacing(8);
    raised(what.boxed(), answers.boxed())
}

fn answer<'a>(label: &'static str, message: Message) -> FocusableButton<'a, Message> {
    focusable_button(text(label).width(Fill).align_x(Horizontal::Center), message).width(Fill)
}

/// A card of `what` over `answers`, which takes the clicks on it.
fn raised<'a>(what: Element<'a, Message>, answers: Element<'a, Message>) -> Element<'a, Message> {
    opaque(
        container(column![what, answers].spacing(12))
            .width(CARD_WIDTH)
            .padding(16)
            .style(look::raised),
    )
    .boxed()
}

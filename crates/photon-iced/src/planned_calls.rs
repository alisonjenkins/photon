//! Calls planned for a time: one drawn in its message, and the card that plans one.
//!
//! The area keeps only what is being typed; the core reads the time and counts who comes
//! ([`photon_api::planned_calls`]).

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::Row;
use iced::widget::container;
use iced::widget::text;
use iced::widget::text_input;
use iced::widget::tooltip;
use photon_api::EventId;
use photon_api::planned_calls::Attendance;
use photon_api::planned_calls::AttendanceRow;
use photon_api::planned_calls::LENGTHS;
use photon_api::planned_calls::NewPlannedCall;
use photon_api::planned_calls::NotPlanned;
use photon_api::planned_calls::PlannedCallRow;
use photon_api::planned_calls::USUAL_LENGTH;
use photon_api::scheduled::SendAt;
use photon_api::scheduled::SendChoice;
use photon_text::tr;
use photon_text::trn;

use crate::call_bar::CallBarMsg;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;
use crate::timeline::chip_style;

/// The button beside those that start a call, which opens the card.
pub const PLAN: &str = "Plan a call";

/// The card's title.
pub const TITLE: &str = "Plan a call";

/// The card's button that sends the plan.
pub const SEND_PLAN: &str = "Send plan";

/// The answers under a planned call.
pub const GOING: &str = "Going";
pub const CANNOT_GO: &str = "Can't go";

/// The button under a planned call that joins the room's call, or starts it.
pub const JOIN: &str = "Join the call";

/// What a planned call says once its time has passed.
pub const OVER: &str = "This call's time has passed.";

/// The field for what the call is about, which takes focus when the card opens.
pub const TITLE_FIELD: &str = "planned-call-title";

/// How wide a planned call grows in its message, and the card.
const WIDTH: f32 = 420.0;
const CARD_WIDTH: f32 = 520.0;

/// How wide the words of who comes grow.
const WHO_WIDTH: f32 = 260.0;

/// What planned calls react to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlannedCallMsg {
    /// Open the card.
    Open,
    /// Text typed as what it is about.
    Title(String),
    /// Text typed as the time.
    Time(String),
    /// A press on an offered time, by its place.
    Pick(usize),
    /// How long it takes, in minutes.
    Length(u32),
    /// Send the plan as it is.
    Send,
    /// It was sent, or why it was not.
    Sent(Result<(), NotPlanned>),
    Close,
    /// A press on an answer under the planned call `event`.
    Answer { event: EventId, answer: Attendance },
}

const fn send(message: PlannedCallMsg) -> Message {
    Message::PlannedCall(message)
}

/// The open card.
#[derive(Debug)]
struct Card {
    choices: Vec<SendChoice>,
    /// The offered time that is picked; typing a time lets go of it.
    picked: Option<usize>,
    title: String,
    typed: String,
    minutes: u32,
    sending: bool,
    refused: Option<NotPlanned>,
}

/// The card as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct PlannedCallsArea {
    card: Option<Card>,
}

impl PlannedCallsArea {
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// Open the card with these times to offer.
    pub fn open(&mut self, choices: Vec<SendChoice>) {
        self.card = Some(Card {
            choices,
            picked: None,
            title: String::new(),
            typed: String::new(),
            minutes: USUAL_LENGTH,
            sending: false,
            refused: None,
        });
    }

    pub fn close(&mut self) {
        self.card = None;
    }

    pub fn set_title(&mut self, title: String) {
        if let Some(card) = &mut self.card {
            card.title = title;
        }
    }

    pub fn set_time(&mut self, typed: String) {
        if let Some(card) = &mut self.card {
            card.typed = typed;
            card.picked = None;
            card.refused = None;
        }
    }

    pub fn pick(&mut self, choice: usize) {
        if let Some(card) = &mut self.card {
            card.picked = Some(choice);
            card.typed.clear();
            card.refused = None;
        }
    }

    pub const fn set_length(&mut self, minutes: u32) {
        if let Some(card) = &mut self.card {
            card.minutes = minutes;
        }
    }

    /// The plan to send, once: `None` while it is on its way.
    pub fn take_plan(&mut self) -> Option<NewPlannedCall> {
        let card = self.card.as_mut().filter(|card| !card.sending)?;
        card.sending = true;
        card.refused = None;
        let picked = card.picked.and_then(|index| card.choices.get(index));
        Some(NewPlannedCall {
            title: card.title.clone(),
            at: picked.map_or_else(|| SendAt::Typed(card.typed.clone()), |choice| choice.at.clone()),
            minutes: card.minutes,
        })
    }

    /// The plan went out: close its card. Or it did not: say why, and keep what was typed.
    pub fn sent(&mut self, sent: Result<(), NotPlanned>) {
        match (sent, &mut self.card) {
            (Err(why), Some(card)) => {
                card.sending = false;
                card.refused = Some(why);
            }
            // One opened since is another plan.
            (Ok(()), Some(card)) if card.sending => self.card = None,
            _ => {}
        }
    }

    /// The card, or `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let card = self.card.as_ref()?;
        let mut lines = Column::<Element<'_, Message>>::new()
            .spacing(10)
            .push(text(tr(TITLE)).size(20).boxed())
            .push(
                text_input(tr!("What is it about?"), &card.title)
                    .id(TITLE_FIELD)
                    .on_input(|title| send(PlannedCallMsg::Title(title)))
                    .on_submit(send(PlannedCallMsg::Send))
                    .boxed(),
            )
            .push(times(card))
            .push(
                text_input(tr!("Or a time: 17:30, or 2026-12-25 09:00"), &card.typed)
                    .on_input(|time| send(PlannedCallMsg::Time(time)))
                    .on_submit(send(PlannedCallMsg::Send))
                    .boxed(),
            )
            .push(lengths(card.minutes));
        if let Some(why) = card.refused {
            lines = lines.push(text(why.to_string()).style(text::danger).boxed());
        }
        let first = if card.sending {
            text(tr!("Sending…")).style(look::quiet_text).boxed()
        } else {
            focusable_button(text(tr(SEND_PLAN)), send(PlannedCallMsg::Send)).boxed()
        };
        let cancel =
            focusable_button(text(tr!("Cancel")), send(PlannedCallMsg::Close)).style(look::secondary);
        let buttons = Row::<Element<'_, Message>>::new()
            .spacing(8)
            .align_y(Center)
            .push(first)
            .push(cancel.boxed());
        Some(
            container(lines.push(buttons.boxed()))
                .padding(16)
                .width(Fit.max(CARD_WIDTH))
                .boxed(),
        )
    }
}

/// The offered times, the picked one lit.
fn times(card: &Card) -> Element<'_, Message> {
    let mut times = Row::<Element<'_, Message>>::new().spacing(8);
    for (index, choice) in card.choices.iter().enumerate() {
        times = times.push(
            focusable_button(
                text(choice.label.to_string()),
                send(PlannedCallMsg::Pick(index)),
            )
            .style(chip_style(card.picked == Some(index)))
            .boxed(),
        );
    }
    times.wrap().boxed()
}

/// "30 minutes", "1 hour".
fn length_label(minutes: u32) -> String {
    match minutes {
        hours if hours.is_multiple_of(60) => trn!(hours / 60, tr!("1 hour"), "{n} hours"),
        _ => trn!(minutes, tr!("1 minute"), "{n} minutes"),
    }
}

fn lengths<'a>(picked: u32) -> Element<'a, Message> {
    let mut lengths = Row::<Element<'_, Message>>::new().spacing(8);
    for minutes in LENGTHS {
        lengths = lengths.push(
            focusable_button(
                text(length_label(minutes)),
                send(PlannedCallMsg::Length(minutes)),
            )
            .style(chip_style(picked == minutes))
            .boxed(),
        );
    }
    lengths.boxed()
}

/// The planned call of a message, and the `reminder` of it that waits. `event` is the
/// message's, where a press can act on it.
pub fn planned_call<'a>(
    call: &PlannedCallRow,
    event: Option<&EventId>,
    reminder: Option<&str>,
) -> Element<'a, Message> {
    let mut lines = Column::<Element<'_, Message>>::new()
        .spacing(6)
        .width(Fill)
        .push(text(call.title.to_string()).size(look::size::MESSAGE).boxed())
        .push(text(call.when.to_string()).size(look::size::BODY).boxed());
    if call.over {
        lines = lines.push(
            text(tr(OVER))
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .boxed(),
        );
    }
    // Who came still reads once it is over; only the presses go.
    let event = event.filter(|_| !call.over);
    let mut foot = Row::<Element<'_, Message>>::new()
        .spacing(8)
        .align_y(Center)
        .push(answer(tr(GOING), &call.going, Attendance::Going, event))
        .push(answer(
            tr(CANNOT_GO),
            &call.cannot_go,
            Attendance::CannotGo,
            event,
        ));
    if event.is_some() {
        foot = foot.push(
            focusable_button(
                text(tr(JOIN)).size(look::size::SMALL),
                Message::CallBar(CallBarMsg::Join),
            )
            .padding([4, 12])
            .style(look::primary)
            .boxed(),
        );
    }
    lines = lines.push(foot.boxed());
    if let Some(reminder) = reminder {
        let line = text(reminder.to_owned()).size(look::size::SMALL);
        lines = lines.push(line.style(look::quiet_text).boxed());
    }
    container(lines)
        .padding(12)
        .width(Fit.max(WIDTH))
        .style(look::raised)
        .boxed()
}

/// One answer with how many gave it. The number has its place from the start, so the first
/// answer moves nothing.
fn answer<'a>(
    label: &str,
    given: &AttendanceRow,
    answer: Attendance,
    event: Option<&EventId>,
) -> Element<'a, Message> {
    let words = text(format!("{label} {}", given.count)).size(look::size::SMALL);
    let line = match event {
        Some(event) => {
            let press = PlannedCallMsg::Answer {
                event: event.clone(),
                answer,
            };
            focusable_button(words, send(press))
                .padding([4, 12])
                .style(chip_style(given.mine))
                .boxed()
        }
        None => container(words).padding([4, 12]).boxed(),
    };
    let Some(who) = &given.who else {
        return line;
    };
    let card = container(text(who.to_string()).size(look::size::SMALL))
        .width(Fit.max(WHO_WIDTH))
        .padding([6, 10])
        .style(look::raised);
    tooltip(line, card)
        .position(tooltip::Position::Top)
        .gap(4)
        .boxed()
}

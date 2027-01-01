//! Captions of the call (spec 021 B16): the control in the call bar, the card that fetches
//! the speech model, and the words over the foot of the pictures.

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::column;
use iced::widget::container;
use iced::widget::popover;
use iced::widget::row;
use iced::widget::stack;
use iced::widget::text;
use photon_api::captions::CaptionLine;
use photon_api::captions::Captions;
use photon_api::captions::CaptionsVm;
use photon_text::tr;

use crate::call_bar::BarMenu;
use crate::call_bar::CallBarMsg;
use crate::call_bar::MENU_GAP;
use crate::call_bar::Style;
use crate::call_bar::control;
use crate::call_bar::opener;
use crate::call_bar::worded;
use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;
use crate::tile_chrome::fallback_name;

/// What captions do, said before the model is fetched.
const EXPLAINED: &str = "Shows what the others say, in English. This computer writes it \
    down: no sound leaves it. It needs a speech model first, which it fetches once from \
    huggingface.co.";

/// The control: it turns captions on or off, or opens the card that fetches the model right
/// above itself. `None` where there can be none.
pub fn button<'a>(captions: &CaptionsVm, open: bool) -> Option<Element<'a, Message>> {
    let (label, press, style) = face(captions)?;
    Some(match &captions.captions {
        Captions::Starting | Captions::Fetching { .. } => worded(Icon::Captions, label, press, style),
        _ if matches!(press, CallBarMsg::Captions(_)) => control(Icon::Captions, label, press, style),
        Captions::On | Captions::Off | Captions::Failed { .. } => {
            let toggle = if open {
                // The click also counts as outside the card, so both close it.
                CallBarMsg::CloseMenu
            } else {
                CallBarMsg::Menu(BarMenu::Captions)
            };
            popover(
                opener(Icon::Captions, tr!("Captions"), toggle, open),
                open.then(|| card(captions)),
            )
            .position(iced::widget::popover::Position::Top)
            .gap(MENU_GAP)
            .on_close(Message::CallBar(CallBarMsg::CloseMenu))
            .boxed()
        }
    })
}

/// What the control says, does when pressed, and looks like. It opens [`card`] while something
/// is to be told first. `None` where there are no captions.
pub fn face(captions: &CaptionsVm) -> Option<(String, CallBarMsg, Style)> {
    if !captions.offered {
        return None;
    }
    let press = CallBarMsg::Captions(!captions.wanted());
    let captions_word = || tr!("Captions").to_owned();
    Some(match &captions.captions {
        Captions::On => (captions_word(), press, Style::On),
        Captions::Starting => (tr!("Starting\u{2026}").to_owned(), press, Style::On),
        Captions::Fetching { percent } => {
            (tr!("Fetching {percent} %", percent = percent), press, Style::On)
        }
        Captions::Off if captions.to_fetch == 0 => (captions_word(), press, Style::Quiet),
        Captions::Off | Captions::Failed { .. } => {
            (captions_word(), CallBarMsg::Menu(BarMenu::Captions), Style::Quiet)
        }
    })
}

/// What captions need, and the button that fetches it.
pub fn card<'a>(captions: &CaptionsVm) -> Element<'a, Message> {
    let mut card = Column::<Element<'a, Message>>::new().spacing(8);
    if let Captions::Failed { reason } = &captions.captions {
        let words = tr!("The captions stopped: {reason}.", reason = reason);
        card = card.push(
            text(words)
                .size(look::size::SMALL)
                .style(look::alarm_text)
                .boxed(),
        );
    }
    let start = if captions.to_fetch == 0 {
        tr!("Try again").to_owned()
    } else {
        card = card.push(text(tr(EXPLAINED)).size(look::size::SMALL).boxed());
        tr!("Fetch {size} MB", size = captions.to_fetch.div_ceil(1_000_000))
    };
    let start = focusable_button(
        text(start).size(look::size::BODY),
        Message::CallBar(CallBarMsg::Captions(true)),
    )
    .padding([6, 12])
    .style(look::primary);
    container(card.push(start.boxed()))
        .width(280)
        .padding(12)
        .style(look::raised)
        .boxed()
}

/// `call` with the latest lines over its foot. They take no room of their own, so the
/// pictures stay where they are as people talk.
pub fn over<'a>(call: Element<'a, Message>, captions: &'a CaptionsVm) -> Element<'a, Message> {
    if captions.lines.is_empty() {
        return stack![call].boxed();
    }
    let lines = captions.lines.iter().map(line);
    let lines = container(column(lines).spacing(4).align_x(Center));
    let foot = container(lines).width(Fill).height(Fill);
    let foot = foot.padding(12).align_x(Center).align_y(iced::Bottom);
    stack![call, foot].boxed()
}

fn line(line: &CaptionLine) -> Element<'_, Message> {
    let name = text(fallback_name(&line.user)).style(look::quiet_text);
    let words = text(line.text.as_str());
    let both = [name, words].map(|text| text.size(look::size::BODY).boxed());
    container(row(both).spacing(8))
        .width(Fit.max(640))
        .padding([4, 10])
        .style(look::raised)
        .boxed()
}

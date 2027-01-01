//! Raised hands and emoji in the call (spec 021 C5): the two controls in the call bar, the
//! badge on a tile, and who is waiting to speak, beside the call's status.

use iced::Background;
use iced::Border;
use iced::Center;
use iced::Color;
use iced::Element;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::popover;
use iced::widget::row;
use iced::widget::text;
use photon_api::call_reactions::CALL_EMOJI;
use photon_api::call_reactions::CallReactionsVm;
use photon_text::tr;

use crate::call_bar::BarMenu;
use crate::call_bar::CallBarMsg;
use crate::call_bar::MENU_GAP;
use crate::call_bar::Style;
use crate::call_bar::control;
use crate::call_bar::opener;
use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;
use crate::tile_chrome::fallback_name;

/// The emoji in one row of the menu.
const PER_ROW: usize = 6;
const GLYPH: f32 = 24.0;
/// A sent emoji on its tile, large enough to see across a grid.
const ON_TILE: f32 = 40.0;
const HAND: &str = "\u{270b}";

/// The hand: lit while this user's is up.
pub(crate) fn hand<'a>(reactions: &CallReactionsVm) -> Element<'a, Message> {
    let (label, style) = hand_face(reactions);
    control(Icon::Hand, label, CallBarMsg::RaiseHand(!reactions.own_hand), style)
}

/// What the hand's control says and looks like.
pub(crate) fn hand_face(reactions: &CallReactionsVm) -> (&'static str, Style) {
    if reactions.own_hand {
        (tr!("Lower hand"), Style::On)
    } else {
        (tr!("Raise hand"), Style::Quiet)
    }
}

/// The control that opens the emoji right above itself; a click outside closes them.
pub(crate) fn react<'a>(open: bool) -> Element<'a, Message> {
    let toggle = if open {
        // The click also counts as outside the menu, so both close it.
        CallBarMsg::CloseMenu
    } else {
        CallBarMsg::Menu(BarMenu::Reactions)
    };
    popover(
        opener(Icon::Smile, tr!("React"), toggle, open),
        open.then(emoji),
    )
    .position(iced::widget::popover::Position::Top)
    .gap(MENU_GAP)
    .on_close(Message::CallBar(CallBarMsg::CloseMenu))
    .boxed()
}

/// The emoji to react with.
pub(crate) fn emoji<'a>() -> Element<'a, Message> {
    let rows = CALL_EMOJI.chunks(PER_ROW).map(|chunk| {
        row(chunk.iter().map(|emoji| {
            focusable_button(
                text(emoji.emoji).size(GLYPH),
                Message::CallBar(CallBarMsg::React(*emoji)),
            )
            .padding(6)
            .style(look::ghost)
            .boxed()
        }))
        .spacing(2)
        .boxed()
    });
    container(column(rows).spacing(2))
        .padding(8)
        .style(look::raised)
        .boxed()
}

/// What a tile's top left corner wears: the person's raised hand with their place in line, and
/// the emoji they sent. `None` when they have neither.
pub(crate) fn badge<'a, M: 'a>(
    place: Option<usize>,
    reaction: Option<&str>,
) -> Option<Element<'a, M>> {
    let hand = place.map(|place| {
        container(text(format!("{HAND} {place}")).size(look::size::BODY))
            .padding([3, 9])
            .style(|theme| container::Style {
                background: Some(Background::Color(look::accent(theme))),
                text_color: Some(Color::WHITE),
                border: Border::default().rounded(14),
                ..container::Style::default()
            })
            .boxed()
    });
    let reaction = reaction.map(|emoji| text(emoji.to_owned()).size(ON_TILE).boxed());
    if hand.is_none() && reaction.is_none() {
        return None;
    }
    Some(
        row(hand.into_iter().chain(reaction))
            .spacing(8)
            .align_y(Center)
            .boxed(),
    )
}

/// `status`, the call's own line, and after it whose hands are up, the first to raise it first:
/// tiles can be small, or hidden behind a shared screen.
pub(crate) fn beside_status(status: String, reactions: &CallReactionsVm) -> String {
    if reactions.hands.is_empty() {
        return status;
    }
    let names: Vec<String> = reactions.hands.iter().map(fallback_name).collect();
    format!("{status} {HAND} {}", names.join(", "))
}

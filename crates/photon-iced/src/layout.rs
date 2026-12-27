//! Where each area's view goes in the window: the room list (with the spaces rail) beside or
//! above the chat, and in a call the stage between them, as [`crate::panels`] decides.
//!
//! This module only places finished views. Each area draws itself in its own module, so
//! a lane that changes one area does not touch the placing.

use iced::Widget as _;
use iced::widget::{Space, column, container, mouse_area, opaque, row, stack, text};
use iced::{Element, Fill, FillPortion};

use photon_api::keymap::Action;
use photon_api::keymap::KeymapVm;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::look::space;
use crate::panels::{Divider, GAP, PanelMsg, Placed, Rooms, Stage, toggle_label};
use crate::shell::Message;
use crate::shortcuts::with_keys;
use crate::side;
use crate::side::Side;

/// The room list's share of a narrow window's height above the chat, as Bevy's.
const ROOMS_ABOVE_SHARE: u16 = 38;
/// The stage's share of a narrow window's height above the chat in a call, as Bevy's.
const STAGE_ABOVE_SHARE: u16 = 55;
/// The room drawer's width over a watch party's stage: the rail and a room list column.
const WATCH_DRAWER: f32 = 380.0;

/// The drawn views of every area, ready to place.
pub struct Areas<'a> {
    pub banner: Element<'a, Message>,
    /// The sign-in form while signed out; nothing once signed in.
    pub sign_in: Option<Element<'a, Message>>,
    /// The spaces rail, unless the user hid it.
    pub rail: Option<Element<'a, Message>>,
    pub rooms: Element<'a, Message>,
    pub timeline: Element<'a, Message>,
    pub composer: Element<'a, Message>,
    /// The side panel's page, while one is open.
    pub side: Option<Side<'a>>,
    pub stage: Element<'a, Message>,
    pub settings: Element<'a, Message>,
    /// The open room's name, over its chat, unless the drawer covers the chat.
    pub title: Option<Element<'a, Message>>,
    /// The buttons of the side panel's pages, where they fit beside that name.
    pub openers: Option<Element<'a, Message>>,
    /// The button that folds the chat of a call away, or shows it again.
    pub chat_button: Option<Element<'a, Message>>,
    /// The shortcuts in force, for the tips of the buttons that have one.
    pub keys: &'a KeymapVm,
    /// Where the panels go in this window.
    pub placed: Placed,
}

/// Place `areas` in the window.
#[must_use]
pub fn arrange(areas: Areas<'_>) -> Element<'_, Message> {
    if let Some(form) = areas.sign_in {
        // There are no rooms yet. The settings stay in reach: a server behind a proxy needs them.
        // They come after the form, so that Tab goes to it first, and in the lower corner, which
        // the card leaves free on a phone too.
        let settings = container(areas.settings).align_right(Fill).align_bottom(Fill);
        let settings = settings.padding(space::CARD_PADDING);
        return column![areas.banner, stack![form, settings].height(Fill)]
            .spacing(GAP)
            .boxed();
    }
    let placed = areas.placed;
    let toggle: Element<'_, Message> = focusable_button(
        text(toggle_label(placed.rooms)).size(look::size::SMALL),
        panel(PanelMsg::ToggleRooms),
    )
    .padding([3, 8])
    .style(look::ghost)
    .boxed();
    let toggle = with_keys(toggle, areas.keys, Action::ToggleRoomList);
    if matches!(placed.stage, Some(Stage::Alone)) {
        return watch_party(areas, toggle);
    }
    if matches!(placed.rooms, Rooms::Alone) {
        return rooms_alone(areas);
    }
    let toggle = iced::widget::Row::with_children([toggle])
        .extend(areas.chat_button)
        .spacing(4)
        .boxed();
    // The Settings button shares the row the room list's button already heads, so it
    // takes no height of its own from the chat or the stage.
    let toggle = heading(toggle, areas.title, areas.openers, areas.settings);
    // The spaces rail goes with the room list, as in Bevy: hidden, above or in the drawer
    // together.
    // The rail floats on the sky; the room list sits on its own island.
    let rooms: Element<'_, Message> = row![]
        .extend(areas.rail)
        .push(island(areas.rooms))
        .spacing(GAP)
        .width(Fill)
        .boxed();
    // Out of a call the call area (its status line and the join button) sits under the
    // composer; while one is held it is the stage, placed beside or above the chat.
    let (stage, foot) = if placed.stage.is_some() {
        (Some(areas.stage), None)
    } else {
        (None, Some(areas.stage))
    };
    let stage = || island(or_space(stage));
    let chat = side::beside(
        column![areas.timeline, areas.composer]
            .spacing(8)
            .width(Fill)
            .height(Fill)
            .boxed(),
        areas.side,
    );
    // The button heads the chat, as Bevy's header button does; while the drawer covers the
    // chat it heads the drawer instead, so it is never under it.
    let (chat, rooms): (Element<'_, Message>, Option<Element<'_, Message>>) = match placed.rooms {
        Rooms::Drawer => {
            let chat = chat_column(None, chat, foot);
            let over = column![toggle, rooms].spacing(8);
            (stack![chat, drawer(over.boxed())].boxed(), None)
        }
        Rooms::Hidden | Rooms::Away | Rooms::Rail | Rooms::Alone => {
            (chat_column(Some(toggle), chat, foot), None)
        }
        Rooms::Column(_) | Rooms::Above => {
            (chat_column(Some(toggle), chat, foot), Some(rooms))
        }
    };
    let body: Element<'_, Message> = match (placed.stage, placed.rooms, rooms) {
        (None, Rooms::Above, Some(rooms)) => column![
            container(rooms).height(FillPortion(ROOMS_ABOVE_SHARE)),
            container(chat).height(FillPortion(100 - ROOMS_ABOVE_SHARE)),
        ]
        .spacing(GAP)
        .height(Fill)
        .boxed(),
        (Some(Stage::Above), _, _) => column![
            container(stage()).height(FillPortion(STAGE_ABOVE_SHARE)),
            container(chat).height(FillPortion(100 - STAGE_ABOVE_SHARE)),
        ]
        .spacing(GAP)
        .height(Fill)
        .boxed(),
        (_, _, rooms) => in_a_row(placed, rooms, stage, chat),
    };
    column![areas.banner]
        .push(body)
        .spacing(GAP)
        .boxed()
}

/// The room list, the stage and the chat side by side, as far as there are any.
fn in_a_row<'a>(
    placed: Placed,
    rooms: Option<Element<'a, Message>>,
    stage: impl FnOnce() -> Element<'a, Message>,
    chat: Element<'a, Message>,
) -> Element<'a, Message> {
    // Always five places, some of them empty: the chat keeps its own in the widget
    // tree, so hiding the rooms or joining a call does not lose where its messages
    // were scrolled to.
    let nothing = || Space::new().boxed();
    let (rooms, rooms_edge) = match (rooms, placed.rooms) {
        (Some(rooms), Rooms::Column(width)) => (
            container(rooms).width(width).height(Fill).boxed(),
            handle(Divider::Rooms),
        ),
        _ => (nothing(), nothing()),
    };
    let wide_stage = || container(stage()).width(Fill).height(Fill).boxed();
    let chat = container(chat).height(Fill);
    let (stage, stage_edge, chat) = match (placed.stage, placed.chat_handle()) {
        (Some(Stage::Beside { .. }), Some(width)) => {
            (wide_stage(), handle(Divider::Chat), chat.width(width))
        }
        (Some(Stage::Beside { chat_width }), None) => (
            wide_stage(),
            Space::new().width(GAP).boxed(),
            chat.width(chat_width),
        ),
        _ => (nothing(), nothing(), chat.width(Fill)),
    };
    row![rooms, rooms_edge, stage, stage_edge, chat]
        .height(Fill)
        .boxed()
}

/// A phone with no room open: the spaces rail and the room list under the Settings button.
fn rooms_alone(areas: Areas<'_>) -> Element<'_, Message> {
    let rooms = row![].extend(areas.rail).push(island(areas.rooms)).spacing(GAP).height(Fill);
    column![
        areas.banner,
        container(areas.settings).align_right(Fill),
        rooms,
    ]
    .spacing(GAP)
    .boxed()
}

/// A watch party: the stage fills the window beside the spaces rail, under the button that
/// opens the room list as a drawer over the stage's left side.
fn watch_party<'a>(areas: Areas<'a>, toggle: Element<'a, Message>) -> Element<'a, Message> {
    let Areas {
        banner,
        rail,
        rooms,
        stage,
        settings,
        placed,
        chat_button,
        ..
    } = areas;
    let stage = island(stage);
    let body: Element<'_, Message> = if matches!(placed.rooms, Rooms::Drawer) {
        let over = column![
            heading(toggle, None, None, settings),
            row![].extend(rail).push(island(rooms)).spacing(GAP)
        ]
        .spacing(8);
        let side = container(drawer(over.boxed())).width(WATCH_DRAWER);
        stack![stage, row![side, Space::new().width(Fill)]].boxed()
    } else {
        // The rail column is narrow, so here the Settings button sits at its foot.
        row![
            column![toggle]
                .extend(chat_button)
                .extend(rail)
                .push(Space::new().height(Fill).boxed())
                .push(settings)
                .spacing(8)
                .height(Fill),
            stage
        ]
        .spacing(GAP)
        .height(Fill)
        .boxed()
    };
    column![banner]
        .push(body)
        .spacing(GAP)
        .boxed()
}

/// The room list's button with the Settings button at the row's right end.
fn heading<'a>(
    toggle: Element<'a, Message>,
    title: Option<Element<'a, Message>>,
    openers: Option<Element<'a, Message>>,
    settings: Element<'a, Message>,
) -> Element<'a, Message> {
    row![toggle, title.unwrap_or_else(|| Space::new().width(Fill).boxed())]
        .extend(openers)
        .push(settings)
        .spacing(8)
        .align_y(iced::Center)
        .boxed()
}

/// `element`, or nothing where there is none.
fn or_space(element: Option<Element<'_, Message>>) -> Element<'_, Message> {
    element.unwrap_or_else(|| Space::new().boxed())
}

/// The chat: the room list's button over `chat` (the timeline, the composer and the side
/// panel), and under them the call area out of a call.
fn chat_column<'a>(
    toggle: Option<Element<'a, Message>>,
    chat: Element<'a, Message>,
    foot: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    island(
        iced::widget::Column::with_children(toggle)
            .push(chat)
            .extend(foot)
            .spacing(8)
            .width(Fill)
            .height(Fill)
            .boxed(),
    )
}

/// `content` on a floating island: the frosted card each column sits on.
fn island(content: Element<'_, Message>) -> Element<'_, Message> {
    container(content)
        .padding(space::CARD_PADDING)
        .width(Fill)
        .height(Fill)
        .style(look::island)
        .boxed()
}

/// The room list over the chat, taking its clicks.
fn drawer(rooms: Element<'_, Message>) -> Element<'_, Message> {
    opaque(
        container(rooms)
            .width(Fill)
            .height(Fill)
            .padding(space::CARD_PADDING)
            .style(look::raised),
    )
    .boxed()
}

/// The gap that drags the panel beside it.
fn handle<'a>(divider: Divider) -> Element<'a, Message> {
    mouse_area(Space::new().width(GAP).height(Fill))
        .on_press(panel(PanelMsg::Grab(divider)))
        .interaction(iced::mouse::Interaction::ResizingHorizontally)
        .boxed()
}

const fn panel(message: PanelMsg) -> Message {
    Message::Panels(message)
}

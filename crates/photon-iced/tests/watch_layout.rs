//! A watch party's layout: the stage fills the window, but the spaces rail and the button
//! that opens the room list stay beside it, so another room's chat is one click away.

mod support;

use iced::Widget as _;
use iced::widget::text;
use iced::{Element, Size};
use iced_test::simulator;
use photon_api::keymap::KeymapVm;
use photon_iced::layout::{Areas, arrange};
use photon_iced::panels::{PanelMsg, PanelsArea};
use photon_iced::shell::Message;

fn label(words: &str) -> Element<'_, Message> {
    text(words).boxed()
}

fn drawn(panels: &PanelsArea) -> impl Fn(&str) -> bool + use<> {
    let placed = panels.place_folded(true, true);
    let phone = panels.is_phone();
    let keys = KeymapVm::default();
    move |words: &str| {
        let areas = || Areas {
            banner: label(""),
            sign_in: None,
            rail: Some(label("the spaces rail")),
            rooms: label("the room list"),
            timeline: label("the chat"),
            composer: label("the composer"),
            side: None,
            stage: label("the shared screen"),
            settings: label(""),
            chat_button: Some(label("Show chat")),
            keys: &keys,
            phone,
            title: None,
            openers: None,
            placed,
        };
        simulator(arrange(areas())).find(words).is_ok()
            || support::named_button(arrange(areas()), words).is_some()
    }
}

fn wide_call() -> PanelsArea {
    let mut panels = PanelsArea::default();
    panels.update(PanelMsg::Resized(Size::new(1920.0, 1080.0)), true);
    panels.update(PanelMsg::RoomPicked, true);
    panels
}

#[test]
fn a_watch_party_folds_the_chat_but_keeps_the_rail_and_the_rooms_button() {
    let shows = drawn(&wide_call());
    assert!(shows("the shared screen"));
    assert!(shows("the spaces rail"), "the rail went with the chat");
    assert!(shows("Open rooms"), "nothing opens the room list");
    assert!(shows("Show chat"), "nothing brings the chat back");
    assert!(!shows("the chat") && !shows("the room list"));
}

#[test]
fn the_button_opens_the_room_list_over_the_stream_and_a_pick_folds_it_again() {
    let mut panels = wide_call();
    panels.update_folded(PanelMsg::ToggleRooms, true, true);
    let shows = drawn(&panels);
    assert!(shows("the room list") && shows("Close rooms"));
    assert!(shows("the shared screen"), "the drawer covers only the stage's side");
    panels.update_folded(PanelMsg::RoomPicked, true, true);
    let shows = drawn(&panels);
    assert!(!shows("the room list") && shows("Open rooms"));
}

#[test]
fn on_a_phone_the_buttons_leave_the_call_the_whole_width() {
    let mut panels = PanelsArea::default();
    panels.update(PanelMsg::Resized(Size::new(400.0, 850.0)), true);
    let shows = drawn(&panels);
    assert!(shows("the shared screen") && shows("Open rooms") && shows("Show chat"));
    assert!(!shows("the spaces rail"), "a column stands beside the call");
    panels.update_folded(PanelMsg::ToggleRooms, true, true);
    let shows = drawn(&panels);
    assert!(shows("the room list") && shows("the spaces rail") && shows("Close rooms"));
}

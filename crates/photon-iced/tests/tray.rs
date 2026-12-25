//! Closing the window with and without an icon in the tray, and what the icon says (spec 021,
//! D4), over the real core with a tray that is only told things.
#![allow(clippy::expect_used)]

mod support;

use std::sync::{Arc, Mutex, PoisonError};

use iced::Task;
use iced::futures::{FutureExt, StreamExt};
use iced::window;
use iced_test::runtime::Action;
use iced_test::runtime::window::Action as WindowAction;
use photon_api::settings::{Edit, SettingsApi};
use photon_client::{RoomSummary, UnreadCounts};
use photon_iced::asked::{Ask, Asks};
use photon_iced::shell::Message;
use photon_platform::tray::{OnTrayPress, Tray, TrayPress, TrayState};
use support::{client, room, send, shell_core_port};

const GENERAL: &str = "!general:example.org";

#[derive(Default)]
struct Bar {
    icon: Mutex<Option<TrayState>>,
    pressed: Mutex<Option<OnTrayPress>>,
}

impl Bar {
    fn press(&self, press: TrayPress) {
        let pressed = self
            .pressed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        pressed.expect("the core listens")(press);
    }

    fn icon(&self) -> Option<TrayState> {
        self.icon
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Tray for Bar {
    fn listen(&self, pressed: OnTrayPress) {
        *self.pressed.lock().unwrap_or_else(PoisonError::into_inner) = Some(pressed);
    }

    fn show(&self, state: TrayState) {
        *self.icon.lock().unwrap_or_else(PoisonError::into_inner) = Some(state);
    }

    fn hide(&self) {
        *self.icon.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn is_visible(&self) -> bool {
        self.icon().is_some()
    }
}

/// What a task asks of the windows.
#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Open,
    Close(window::Id),
    Focus(window::Id),
    Exit,
}

fn asked(task: Task<Message>) -> Vec<Asked> {
    let Some(stream) = iced_test::runtime::task::into_stream(task) else {
        return Vec::new();
    };
    // Opening waits for an answer that no window gives here, so only what is asked at once counts.
    let mut stream = stream;
    let mut asked = Vec::new();
    while let Some(Some(action)) = stream.next().now_or_never() {
        match action {
            Action::Window(WindowAction::Open(..)) => asked.push(Asked::Open),
            Action::Window(WindowAction::Close(id)) => asked.push(Asked::Close(id)),
            Action::Window(WindowAction::GainFocus(id)) => asked.push(Asked::Focus(id)),
            Action::Exit => asked.push(Asked::Exit),
            _ => {}
        }
    }
    asked
}

fn unread(highlights: u64) -> RoomSummary {
    RoomSummary {
        unread: UnreadCounts {
            messages: 2,
            notifications: 2,
            highlights,
        },
        ..room(GENERAL, "General")
    }
}

#[test]
fn with_the_icon_the_window_closes_alone_and_the_icon_brings_it_back() {
    let bar = Arc::new(Bar::default());
    let (mut shell, core, _port) = shell_core_port(client());
    core.use_tray(bar.clone());
    core.edit_setting("startup", "tray", Edit::Toggle(true))
        .expect("switched on");
    assert_eq!(asked(shell.open_main()), [Asked::Open]);
    let main = shell.main_window().expect("a window");

    bar.press(TrayPress::Show);
    assert_eq!(
        asked(shell.update(Message::CoreChanged)),
        [Asked::Focus(main)]
    );
    assert_eq!(
        asked(shell.update(Message::CloseRequested(main))),
        [Asked::Close(main)]
    );
    assert_eq!(shell.main_window(), None);

    bar.press(TrayPress::Show);
    assert_eq!(asked(shell.update(Message::CoreChanged)), [Asked::Open]);
    assert!(shell.main_window().is_some_and(|id| id != main));

    bar.press(TrayPress::Quit);
    assert_eq!(asked(shell.update(Message::CoreChanged)), [Asked::Exit]);
}

#[test]
fn a_link_from_another_app_opens_the_window_again() {
    let (shell, core, _port) = shell_core_port(client());
    let asks = Asks::default();
    let mut shell = shell.with_asks(asks.clone());
    core.use_tray(Arc::new(Bar::default()));
    core.edit_setting("startup", "tray", Edit::Toggle(true))
        .expect("switched on");
    let _ = shell.open_main();
    let main = shell.main_window().expect("a window");
    let _ = shell.update(Message::CloseRequested(main));

    asks.ask(Ask::Open("matrix:u/ann:example.org".to_owned()));
    assert_eq!(asked(shell.update(Message::CoreChanged)), [Asked::Open]);
}

#[test]
fn without_the_icon_closing_the_window_ends_the_app() {
    let (mut shell, core, _port) = shell_core_port(client());
    core.use_tray(Arc::new(Bar::default()));
    let _ = shell.open_main();
    let main = shell.main_window().expect("a window");
    assert_eq!(
        asked(shell.update(Message::CloseRequested(main))),
        [Asked::Exit]
    );
}

#[test]
fn the_icon_says_what_is_unread_in_every_room() {
    let bar = Arc::new(Bar::default());
    let (mut shell, core, port) =
        shell_core_port(client().with_room(room(GENERAL, "General"), Vec::new()));
    core.use_tray(bar.clone());
    core.edit_setting("startup", "tray", Edit::Toggle(true))
        .expect("switched on");
    support::sign_in(&mut shell);
    let mut said = |rooms: Vec<RoomSummary>| {
        port.report_rooms(rooms);
        send(&mut shell, Message::CoreChanged);
        let icon = bar.icon().expect("an icon");
        (icon.label, icon.unread, icon.mentioned)
    };
    assert_eq!(
        said(vec![room(GENERAL, "General")]),
        ("Photon".to_owned(), false, false)
    );
    assert_eq!(
        said(vec![unread(0)]),
        ("Photon: 2 unread".to_owned(), true, false)
    );
    let two = vec![
        unread(1),
        RoomSummary {
            room_id: "!b:example.org".to_owned(),
            ..unread(0)
        },
    ];
    assert_eq!(said(two), ("Photon: 4 unread".to_owned(), true, true));
}

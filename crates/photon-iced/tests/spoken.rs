//! What a screen reader is told of the windows, and what it can do in them.
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex;

use iced_test::futures::futures::StreamExt;
use iced_test::runtime::Action;
use iced_test::runtime::task;
use photon_core::FakeCore;
use photon_core::FakePort;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_iced::sign_in::Field;
use photon_iced::sign_in::FindServerMsg;
use photon_iced::spoken::ReaderAsks;
use photon_iced::spoken::SpokenMsg;
use photon_platform::screen_reader::Asked;
use photon_platform::screen_reader::Part;
use photon_platform::screen_reader::PartId;
use photon_platform::screen_reader::Role;
use photon_platform::screen_reader::Screen;
use photon_platform::screen_reader::ScreenReader;
use photon_platform::screen_reader::WindowId;
use support::client;
use support::keyboard::Keyboard;
use support::message_from_bob;
use support::room;
use support::shell;
use support::shell_with_port;

/// A screen reader that keeps what it was last shown, how often it was shown something, and
/// what it was told to say.
#[derive(Default)]
struct Kept(Mutex<(Screen, usize)>, Mutex<Vec<(WindowId, String)>>);

impl ScreenReader for Kept {
    fn show(&self, screens: &[Screen]) {
        let [screen] = screens else {
            panic!("only the main window is open: {screens:#?}");
        };
        let mut kept = self.0.lock().expect("no test panics with it");
        kept.0 = screen.clone();
        kept.1 = kept.1.saturating_add(1);
    }

    fn say(&self, window: WindowId, words: &str) {
        let mut said = self.1.lock().expect("no test panics with it");
        said.push((window, words.to_owned()));
    }

    fn window_focused(&self, _window: WindowId, _focused: bool) {}
}

impl Kept {
    fn screen(&self) -> Screen {
        self.0.lock().expect("no test panics with it").0.clone()
    }

    fn times(&self) -> usize {
        self.0.lock().expect("no test panics with it").1
    }

    /// What it was told to say in `window`.
    fn said(&self, window: WindowId) -> Vec<String> {
        let said = self.1.lock().expect("no test panics with it").clone();
        let there = said.into_iter().filter(|(at, _)| *at == window);
        there.map(|(_, words)| words).collect()
    }

    fn part(&self, name: &str) -> Part {
        let screen = self.screen();
        let part = screen.parts.iter().find(|part| part.name == name);
        part.cloned().unwrap_or_else(|| panic!("no {name:?} in {screen:#?}"))
    }
}

/// A window whose widgets live on between messages, and a screen reader for it.
struct Window {
    shell: Shell<FakeCore>,
    widgets: Keyboard,
    kept: Arc<Kept>,
    asks: ReaderAsks,
    runtime: tokio::runtime::Runtime,
}

impl Window {
    /// The sign-in form, with a screen reader that has not said yet that it listens.
    fn new() -> Self {
        let kept = Arc::new(Kept::default());
        let asks = ReaderAsks::default();
        let way: Arc<dyn ScreenReader> = kept.clone();
        Self {
            shell: shell(client()).with_screen_reader(way, asks.clone()),
            widgets: Keyboard::new(),
            kept,
            asks,
            runtime: tokio::runtime::Runtime::new().expect("a tokio runtime"),
        }
    }

    fn listening() -> Self {
        let mut window = Self::new();
        window.ask(Asked::Started);
        window
    }

    fn ask(&mut self, asked: Asked) {
        self.asks.ask(asked);
        self.send(Message::CoreChanged);
    }

    /// Send `message`, and do all it starts, operations on the widgets too.
    fn send(&mut self, message: Message) {
        let mut messages = VecDeque::from([message]);
        while let Some(message) = messages.pop_front() {
            let Some(mut actions) = task::into_stream(self.shell.update(message)) else {
                continue;
            };
            while let Some(action) = self.runtime.block_on(actions.next()) {
                match action {
                    Action::Output(message) => messages.push_back(message),
                    Action::Widget(operation) => {
                        messages.extend(self.widgets.run(self.shell.view(), operation));
                    }
                    _ => {}
                }
            }
        }
    }
}

#[test]
fn nothing_is_told_until_a_screen_reader_listens() {
    let mut window = Window::new();
    window.send(Message::CoreChanged);
    assert_eq!(window.kept.times(), 0);

    window.ask(Asked::Started);

    assert_eq!(window.kept.part("Continue").role, Role::Button);
    assert_eq!(window.kept.part("Sign in").role, Role::Words);

    window.ask(Asked::Stopped);
    let times = window.kept.times();
    window.send(Message::SignIn(Field::Homeserver, "example.org".to_owned()));
    assert_eq!(window.kept.times(), times);
}

#[test]
fn a_window_that_stays_the_same_is_told_once() {
    let mut window = Window::listening();
    assert_eq!(window.kept.times(), 1);
    window.send(Message::CoreChanged);
    assert_eq!(window.kept.times(), 1);
}

/// A window that opens while the others are being read asks for all of them again, so they are
/// read twice.
#[test]
fn a_window_read_twice_goes_on_being_told() {
    let mut window = Window::listening();
    let screen = window.kept.screen();
    window.send(Message::Spoken(SpokenMsg::Read(vec![screen])));

    window.send(Message::SignIn(Field::Homeserver, "example.org".to_owned()));

    let parts = window.kept.screen().parts;
    assert!(parts.iter().any(|part| part.typed.as_deref() == Some("example.org")), "{parts:#?}");
}

#[test]
fn a_field_tells_its_name_and_what_is_typed() {
    let mut window = Window::listening();
    let field = |window: &Window| {
        let parts = window.kept.screen().parts;
        parts.into_iter().find(|part| part.role == Role::Field).expect("a field")
    };
    let empty = field(&window);
    assert_eq!((&*empty.name, empty.typed.as_deref()), ("User ID or server", Some("")));

    window.send(Message::SignIn(Field::Homeserver, "example.org".to_owned()));

    let filled = field(&window);
    assert_eq!(filled.typed.as_deref(), Some("example.org"));
    assert_eq!(filled.id, empty.id, "it is still the same field");
}

#[test]
fn a_password_is_never_told() {
    let mut window = Window::listening();
    window.send(Message::SignIn(Field::Homeserver, "example.org".to_owned()));
    window.send(Message::FindServer(FindServerMsg::Submit));
    window.send(Message::SignIn(Field::Password, "hunter2".to_owned()));

    let screen = window.kept.screen();
    let password = screen.parts.iter().find(|part| part.role == Role::Password);
    let password = password.unwrap_or_else(|| panic!("no password field in {screen:#?}"));
    assert_eq!((&*password.name, &password.typed), ("Password", &None));
    assert!(!format!("{screen:?}").contains("hunter2"));
}

#[test]
fn the_screen_reader_moves_the_focus() {
    let mut window = Window::listening();
    let go_on = window.kept.part("Continue").id;

    window.ask(Asked::Focus(go_on));
    assert_eq!(window.kept.screen().focus, Some(go_on));

    let settings = window.kept.part("Settings").id;
    window.ask(Asked::Focus(settings));
    assert_eq!(window.kept.screen().focus, Some(settings));
}

#[test]
fn the_screen_reader_presses_a_button_once() {
    let mut window = Window::listening();
    window.ask(Asked::Press(window.kept.part("Settings").id));
    assert_eq!(window.kept.part("Search settings").role, Role::Field);

    // It is gone, or is another now: nothing is pressed for it.
    let times = window.kept.times();
    window.ask(Asked::Press(PartId(1)));
    assert_eq!(window.kept.times(), times);
}

#[test]
fn a_part_is_told_where_it_is_as_scrolled() {
    let mut window = Window::listening();
    window.ask(Asked::Press(window.kept.part("Settings").id));
    let parts = window.kept.screen().parts;
    let place = |name: &str| window.kept.part(name).place;

    assert!(parts.iter().all(|part| part.place.height > 0.0), "{parts:#?}");
    assert!(place("Search settings").top > place("Settings").top);
}

#[test]
fn a_box_with_its_words_beside_it_has_them_for_its_name() {
    let mut window = Window::listening();
    window.ask(Asked::Press(window.kept.part("Settings").id));
    window.ask(Asked::Press(window.kept.part("Appearance").id));

    assert_eq!(window.kept.part("Dark").role, Role::Choice(true));
    let screen = window.kept.screen();
    let compact = screen.parts.iter().filter(|part| part.name == "Compact messages");
    let roles: Vec<_> = compact.map(|part| part.role).collect();
    assert_eq!(roles, [Role::Words, Role::Switch(false)]);
    assert!(screen.parts.iter().all(|part| !part.name.is_empty()), "{screen:#?}");
}

/// General is open, in a window with the keyboard and a screen reader.
fn in_general() -> (Window, FakePort) {
    let client = client().with_room(
        room("!general:example.org", "General"),
        vec![message_from_bob("one", "lunch?")],
    );
    let kept = Arc::new(Kept::default());
    let asks = ReaderAsks::default();
    let (shell, port) = shell_with_port(client);
    let way: Arc<dyn ScreenReader> = kept.clone();
    let mut shell = shell.with_screen_reader(way, asks.clone());
    support::sign_in(&mut shell);
    support::send(&mut shell, Message::CoreChanged);
    support::click(&mut shell, "General");
    let mut window = Window {
        shell,
        widgets: Keyboard::new(),
        kept,
        asks,
        runtime: tokio::runtime::Runtime::new().expect("a tokio runtime"),
    };
    window.send(Message::WindowFocused(true));
    window.ask(Asked::Started);
    (window, port)
}

fn arrives(window: &mut Window, port: &FakePort, id: &str, body: &str) {
    port.deliver("!general:example.org", message_from_bob(id, body));
    window.send(Message::CoreChanged);
}

#[test]
fn a_new_message_is_said_once() {
    let (mut window, port) = in_general();
    assert_eq!(window.kept.said(WindowId::MAIN), [""; 0], "what was there already is not new");

    arrives(&mut window, &port, "two", "or later");
    window.send(Message::CoreChanged);

    assert_eq!(window.kept.said(WindowId::MAIN), ["Bob: or later"]);
}

#[test]
fn a_message_is_not_said_in_a_window_without_the_keyboard() {
    let (mut window, port) = in_general();
    window.send(Message::WindowFocused(false));
    arrives(&mut window, &port, "two", "or later");
    window.send(Message::WindowFocused(true));
    window.send(Message::CoreChanged);
    assert_eq!(window.kept.said(WindowId::MAIN), [""; 0]);
}

#[test]
fn a_room_in_its_own_window_is_told_and_said_as_that_window() {
    let (mut window, port) = in_general();
    support::click(&mut window.shell, "Open in its own window");
    let id = window.shell.gui().room_window().id().expect("a window");
    let mut widgets = Keyboard::new();
    let screens = widgets.read(window.shell.view_of(id));
    let [own] = screens.as_slice() else {
        panic!("it is one window: {screens:#?}");
    };
    assert_ne!(own.window, WindowId::MAIN);
    assert!(own.title.contains("General"), "{:?}", own.title);
    assert!(own.parts.iter().any(|part| part.name.contains("lunch?")), "{own:#?}");

    window.send(Message::WindowFocused(false));
    window.send(Message::RoomWindowFocused(true));
    window.send(Message::Spoken(SpokenMsg::Window(id, true)));
    arrives(&mut window, &port, "two", "or later");

    assert_eq!(window.kept.said(own.window), ["Bob: or later"]);
    assert_eq!(window.kept.said(WindowId::MAIN), [""; 0]);
}

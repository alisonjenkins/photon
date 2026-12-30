//! Shared by the iced tests: a shell over the real core and its in-memory back-end, and the
//! iced runtime's part, played by hand.
#![allow(dead_code, clippy::expect_used)]

pub mod keyboard;
pub mod selecting;

use std::sync::{Arc, OnceLock};

use iced::futures::StreamExt;
use iced_test::runtime::{Action, Task, task};
use iced_test::simulator;
use photon_client::Poll;
use photon_client::PollAnswer;
use photon_client::SendState;
use photon_client::fake::FakeClient;
use photon_client::{
    Decryption, EventItem, EventRef, ItemBody, ItemContent, Membership, RoomKind, RoomSummary,
    Sender, TimelineItem, UnreadCounts,
};
use photon_core::{CallSpawn, Core, FakeCore, FakePort};
use photon_iced::friends::FriendsMsg;
use photon_iced::menu::MenuMsg;
use photon_iced::shell::{Message, Shell};
use photon_iced::sign_in::{Field, FindServerMsg};
use photon_platform::screen_reader::Role;

use keyboard::Keyboard;

pub const USER: &str = "@alice:example.org";
pub const SECRET: &str = "correct horse battery staple";

/// A client that knows [`USER`] with password [`SECRET`].
pub fn client() -> FakeClient {
    FakeClient::new().with_account(USER, SECRET)
}

pub fn shell(client: FakeClient) -> Shell<FakeCore> {
    shell_with_port(client).0
}

/// A shell whose calls run the fake call task, and the port that records what that task is
/// asked. No call touches a network or a sound device.
pub fn shell_with_port(client: FakeClient) -> (Shell<FakeCore>, FakePort) {
    let (shell, _core, port) = shell_core_port(client);
    (shell, port)
}

/// [`shell_with_port`], with the core the shell runs on, for a test that changes it directly.
pub fn shell_core_port(client: FakeClient) -> (Shell<FakeCore>, Arc<FakeCore>, FakePort) {
    let port = FakePort::new(client);
    let (core, signed_out) = Core::new(port.clone());
    core.calls()
        .wire(Arc::new(port.call_builder()), call_spawn());
    // A card's presence refresh waits a minute in the app; a test does not wait.
    core.set_presence_refresh(std::time::Duration::ZERO);
    core.set_people_pause(std::time::Duration::ZERO);
    core.set_search_pause(std::time::Duration::ZERO);
    // A card's local time reads this clock, so a test knows what it shows.
    core.set_wall_clock(fixed_clock);
    let core = Arc::new(core);
    (Shell::new(Arc::clone(&core), signed_out), core, port)
}

/// 2026-07-01 12:34:56 UTC: 13:34 in London.
const fn fixed_clock() -> u64 {
    1_782_909_296_000
}

/// Runs each call task on one runtime that outlives the test's own, since a join waits on its
/// task while the shell's tasks run on another.
pub fn call_spawn() -> CallSpawn {
    static CALLS: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    let handle = CALLS
        .get_or_init(|| tokio::runtime::Runtime::new().expect("a tokio runtime"))
        .handle()
        .clone();
    Arc::new(move |task| {
        handle.spawn(task);
    })
}

/// Run what `update` handed back to iced, feeding each message it yields back in, as the
/// iced runtime would. A card's presence refresh starts the next one for as long as the card
/// is open, so here each refresh's end only redraws, and no next one starts: a test sends
/// [`Message::PresenceRefreshed`], [`Message::MembersPresenceRefreshed`] or
/// [`FriendsMsg::Refreshed`] itself to refresh again.
pub fn run(shell: &mut Shell<FakeCore>, task: Task<Message>) {
    run_tasks(shell, task);
    // The core's wake hook is not installed in a test; deliver its wake by hand, and run what
    // it starts (such as a picture's load), as iced would.
    let wake = shell.update(Message::CoreChanged);
    run_tasks(shell, wake);
}

/// Run `task` and every task its messages start, with no wake after.
fn run_tasks(shell: &mut Shell<FakeCore>, task: Task<Message>) {
    let runtime = tokio::runtime::Runtime::new().expect("a tokio runtime");
    let mut pending = vec![task];
    while let Some(task) = pending.pop() {
        let Some(stream) = task::into_stream(task) else {
            continue;
        };
        // Anything but a message is dropped as it comes: a widget operation holds the sender
        // of its own answer, so keeping it would leave its stream open for ever. With no
        // widgets here, an operation answers nothing.
        let outputs = stream.filter_map(|action| async move {
            match action {
                Action::Output(message) => Some(message),
                _ => None,
            }
        });
        let messages: Vec<Message> = runtime.block_on(outputs.collect());
        for message in messages {
            match message {
                Message::PresenceRefreshed
                | Message::MembersPresenceRefreshed
                | Message::Friends(FriendsMsg::Refreshed) => {
                    let _ = shell.update(Message::CoreChanged);
                }
                message => pending.push(shell.update(message)),
            }
        }
    }
}

/// Send `message` and run whatever it starts.
pub fn send(shell: &mut Shell<FakeCore>, message: Message) {
    let task = shell.update(message);
    run(shell, task);
}

/// Say which server the account is on, so the form asks for the account.
pub fn find_server(shell: &mut Shell<FakeCore>) {
    let server = "example.org".to_owned();
    let _ = shell.update(Message::SignIn(Field::Homeserver, server));
    send(shell, Message::FindServer(FindServerMsg::Submit));
}

pub fn fill(shell: &mut Shell<FakeCore>, password: &str) {
    find_server(shell);
    for (field, text) in [(Field::Username, USER), (Field::Password, password)] {
        let _ = shell.update(Message::SignIn(field, text.to_owned()));
    }
}

/// Every control in the window has a name for a screen reader to say: the words on it, or what
/// `.named(…)` calls one that shows only an icon.
fn has_names(shell: &Shell<FakeCore>) {
    let screens = Keyboard::new().read(shell.view());
    let parts: Vec<_> = screens.iter().flat_map(|screen| &screen.parts).collect();
    let nameless = parts.iter().position(|part| part.name.is_empty());
    let around = nameless.map(|at| {
        let near = at.saturating_sub(3)..at.saturating_add(4);
        parts
            .get(near.start..near.end.min(parts.len()))
            .unwrap_or_default()
    });
    assert!(
        around.is_none(),
        "a control has no name for a screen reader, among {around:#?}"
    );
}

/// The middle of the button called `name` that shows only an icon.
pub fn named_button(view: iced::Element<'_, Message>, name: &str) -> Option<iced::Point> {
    let screens = Keyboard::new().read(view);
    let mut parts = screens.iter().flat_map(|screen| &screen.parts);
    let place = parts
        .find(|part| part.role == Role::Button && part.name == name)?
        .place;
    Some(iced::Point::new(
        place.width.mul_add(0.5, place.left),
        place.height.mul_add(0.5, place.top),
    ))
}

/// Click the widget showing `label`, or the button with an icon called that, and run what each message it sent starts.
pub fn click(shell: &mut Shell<FakeCore>, label: &str) {
    has_names(shell);
    let button = named_button(shell.view(), label);
    let messages: Vec<Message> = {
        let mut ui = simulator(shell.view());
        let clicked = ui.click(label).is_ok()
            || button.is_some_and(|middle| {
                ui.point_at(middle);
                ui.simulate(iced_test::simulator::click());
                true
            });
        assert!(
            clicked,
            "the window has nothing to click labelled {label:?}"
        );
        ui.into_messages().collect()
    };
    for message in messages {
        send(shell, message);
    }
}

/// Pick `line` in the menu of the room list's "+".
pub fn add_room(shell: &mut Shell<FakeCore>, line: &str) {
    click(shell, "Add or find a room");
    click(shell, line);
}

/// Open the menu of the call one is in, or close it.
pub fn call_options(shell: &mut Shell<FakeCore>) {
    settle_shows(shell, "Call options");
    click(shell, "Call options");
}

/// Pick `line` in the menu of the call one is in, once it is there.
pub fn pick_in_call(shell: &mut Shell<FakeCore>, line: &str) {
    call_options(shell);
    settle_shows(shell, line);
    click(shell, line);
}

/// Whether the menu of the call one is in has `line`.
pub fn call_offers(shell: &mut Shell<FakeCore>, line: &str) -> bool {
    call_options(shell);
    let has = shows(shell, line);
    send(shell, Message::Menu(MenuMsg::Close));
    has
}

/// Draw a frame, and run what each message it sent by itself starts.
pub fn draw(shell: &mut Shell<FakeCore>) {
    has_names(shell);
    let messages: Vec<Message> = {
        let mut ui = simulator(shell.view());
        ui.draw(&iced::Theme::Dark);
        ui.into_messages().collect()
    };
    for message in messages {
        send(shell, message);
    }
}

/// Sign in as [`USER`] through the form.
pub fn sign_in(shell: &mut Shell<FakeCore>) {
    fill(shell, SECRET);
    click(shell, "Sign in");
}

/// Feed the shell `CoreChanged` until `settled` holds, for state that reaches the core
/// asynchronously (the fake call task runs on its own runtime). Panics with `what` if it
/// hasn't settled within five seconds.
pub fn settle_until(
    shell: &mut Shell<FakeCore>,
    what: &str,
    settled: impl Fn(&Shell<FakeCore>) -> bool,
) {
    let start = std::time::Instant::now();
    loop {
        send(shell, Message::CoreChanged);
        if settled(shell) {
            return;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(5),
            "the window never settled: {what}"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Settle until the window shows `text`.
pub fn settle_shows(shell: &mut Shell<FakeCore>, text: &str) {
    settle_until(shell, &format!("shows {text:?}"), |shell| {
        shows(shell, text)
    });
}

/// Settle until the window no longer shows `text`.
pub fn settle_hides(shell: &mut Shell<FakeCore>, text: &str) {
    settle_until(shell, &format!("hides {text:?}"), |shell| {
        !shows(shell, text)
    });
}

/// Whether the window shows exactly `text` somewhere, or a button with an icon called that.
pub fn shows(shell: &Shell<FakeCore>, text: &str) -> bool {
    says(shell, text) || has_button(shell, text)
}

/// Whether the window has exactly `text` in words, not only as the name of a button with an icon.
pub fn says(shell: &Shell<FakeCore>, text: &str) -> bool {
    simulator(shell.view()).find(text).is_ok()
}

/// Whether the window has a button with an icon called `name`.
pub fn has_button(shell: &Shell<FakeCore>, name: &str) -> bool {
    named_button(shell.view(), name).is_some()
}

pub fn room(id: &str, name: &str) -> RoomSummary {
    RoomSummary {
        powers: photon_client::RoomPowers::default(),
        marks: photon_client::RoomMarks::default(),
        topic: None,
        versions: photon_client::RoomVersions::default(),
        public: false,
        call: Vec::new(),
        avatar: None,
        room_id: id.to_owned(),
        display_name: name.to_owned(),
        encrypted: false,
        call_intent: photon_client::CallIntent::Unspecified,
        unread: UnreadCounts {
            messages: 0,
            notifications: 0,
            highlights: 0,
        },
        membership: Membership::Joined,
        kind: RoomKind::Room,
    }
}

/// A running poll with the event id `$<id>` that the account under test started, with one vote,
/// someone else's, for its first answer.
#[must_use]
pub fn own_poll(id: &str, question: &str, answers: &[&str]) -> TimelineItem {
    let mut item = message_from_bob(id, "");
    if let ItemBody::Event(event) = &mut item.body {
        event.send_state = Some(SendState::Sent);
        event.content = ItemContent::Poll(Poll {
            question: question.to_owned(),
            answers: answers
                .iter()
                .enumerate()
                .map(|(index, answer)| PollAnswer {
                    id: index.to_string(),
                    text: (*answer).to_owned(),
                    votes: u32::from(index == 0),
                    mine: false,
                    others: Vec::new(),
                })
                .collect(),
            max_choices: 1,
            disclosed: true,
            voters: 1,
            ended: false,
        });
    }
    item
}

/// A call that Bob planned for the year 2100, with the event id `$<id>`.
#[must_use]
pub fn planned_call(id: &str, title: &str) -> TimelineItem {
    let mut item = message_from_bob(id, "");
    if let ItemBody::Event(event) = &mut item.body {
        event.content = ItemContent::PlannedCall(photon_client::PlannedCall {
            title: title.to_owned(),
            starts_ms: 4_102_477_200_000,
            minutes: 30,
        });
    }
    item
}

/// A text message from Bob, delivered.
pub fn message_from_bob(id: &str, body: &str) -> TimelineItem {
    TimelineItem {
        id: id.to_owned(),
        body: ItemBody::Event(Box::new(EventItem {
            event_ref: EventRef::Remote {
                event_id: format!("${id}"),
            },
            sender: Sender {
                avatar: None,
                user_id: "@bob:example.org".to_owned(),
                display_name: Some("Bob".to_owned()),
            },
            timestamp_ms: 1_700_000_000_000,
            content: ItemContent::Text {
                body: body.to_owned(),
            },
            decryption: Decryption::Plain,
            send_state: None,
            thread_root: None,
            thread_replies: 0,
            in_reply_to: None,
            reactions: Vec::new(),
            edited: false,
            highlighted: false,
            formatted: None,
            readers: Vec::new(),
            mentions: Vec::new(),
        })),
    }
}

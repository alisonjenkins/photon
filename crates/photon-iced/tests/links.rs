//! Links in the iced window: a pressed link opens a room this account is in, goes to the
//! system browser otherwise, or is refused; Copy link puts a permalink on the clipboard.
#![allow(clippy::expect_used)]

mod support;

use std::sync::{Arc, Mutex, PoisonError};

use iced::futures::StreamExt;
use iced_test::core::clipboard::Content;
use iced_test::runtime::{Action, Task, clipboard, task};
use photon_api::EventId;
use photon_api::links::PermalinkFailed;
use photon_iced::asked::{Ask, Asks};
use photon_iced::link_warning::LEAVE_IT;
use photon_iced::link_warning::LinkWarningMsg;
use photon_iced::link_warning::OPEN_ANYWAY;
use photon_iced::room_menu::{COPY_LINK, RoomMenuMsg};
use photon_iced::shell::{LINK_NOT_OPENED, LINK_REFUSED, Message, PERMALINK_FAILED, Shell};
use photon_iced::timeline::OPEN_IN_STEAM;
use photon_iced::timeline::TimelineMsg;
use photon_core::FakeCore;
use support::{click, client, message_from_bob, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";
const RANDOM: &str = "!random:example.org";

/// A signed-in shell with General open, whose links outside go into the returned list.
fn opened() -> (Shell<FakeCore>, Arc<Mutex<Vec<String>>>) {
    let client = client()
        .with_room(
            room(GENERAL, "General"),
            vec![message_from_bob("m1", "see https://a.org")],
        )
        .with_room(room(RANDOM, "Random"), vec![
            message_from_bob("r1", "in random"),
            message_from_bob("r2", "play https://store.steampowered.com/app/504230/Celeste/ ?"),
        ]);
    let opened = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&opened);
    let mut shell = shell(client).with_link_opener(Arc::new(move |href: &str| {
        record
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(href.to_owned());
        Ok(())
    }));
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    click(&mut shell, "General");
    send(&mut shell, Message::CoreChanged);
    (shell, opened)
}

fn open_link(href: &str) -> Message {
    Message::Timeline(TimelineMsg::OpenLink(Arc::from(href)))
}

#[test]
fn a_web_link_goes_to_the_system_browser() {
    let (mut shell, opened) = opened();

    send(&mut shell, open_link("https://a.org"));

    assert_eq!(
        *opened.lock().unwrap_or_else(PoisonError::into_inner),
        ["https://a.org"]
    );
}

#[test]
fn a_link_to_a_joined_room_opens_it_here() {
    let (mut shell, opened) = opened();

    send(&mut shell, open_link("https://matrix.to/#/!random:example.org"));

    assert!(shows(&shell, "in random"), "the linked room did not open");
    assert!(
        opened.lock().unwrap_or_else(PoisonError::into_inner).is_empty(),
        "a room this account is in went to the browser"
    );
}

#[test]
fn a_link_to_a_game_can_be_opened_in_steam() {
    let (mut shell, opened) = opened();
    assert!(!shows(&shell, OPEN_IN_STEAM));
    click(&mut shell, "Random");
    send(&mut shell, Message::CoreChanged);

    click(&mut shell, OPEN_IN_STEAM);

    assert_eq!(
        *opened.lock().unwrap_or_else(PoisonError::into_inner),
        ["steam://store/504230"]
    );
}

#[test]
fn an_unsafe_link_is_refused_and_says_so() {
    let (mut shell, opened) = opened();

    send(&mut shell, open_link("javascript:alert(1)"));

    assert!(shows(&shell, LINK_REFUSED), "the refusal is not shown");
    assert!(opened.lock().unwrap_or_else(PoisonError::into_inner).is_empty());
}

#[test]
fn a_link_the_system_will_not_open_says_so() {
    let (shell, _) = opened();
    let mut shell =
        shell.with_link_opener(Arc::new(|_: &str| Err(std::io::Error::other("no browser"))));

    send(&mut shell, open_link("https://a.org"));

    assert!(shows(&shell, LINK_NOT_OPENED), "the failure is not shown");
}

/// What `task` writes to the clipboard, feeding each message it yields back into `shell`.
/// Each write is answered as it comes, so a task waiting on it finishes.
fn clipboard_writes(shell: &mut Shell<FakeCore>, task: Task<Message>) -> Vec<String> {
    let runtime = tokio::runtime::Runtime::new().expect("a tokio runtime");
    let mut writes = Vec::new();
    let mut pending = vec![task];
    while let Some(task) = pending.pop() {
        let Some(mut stream) = task::into_stream(task) else {
            continue;
        };
        let outputs: Vec<Message> = runtime.block_on(async {
            let mut outputs = Vec::new();
            while let Some(action) = stream.next().await {
                match action {
                    Action::Output(message) => outputs.push(message),
                    Action::Clipboard(clipboard::Action::Write { content, channel }) => {
                        let _ = channel.send(Ok(()));
                        if let Content::Text(text) = content {
                            writes.push(text);
                        }
                    }
                    _ => {}
                }
            }
            outputs
        });
        for message in outputs {
            pending.push(shell.update(message));
        }
    }
    writes
}

#[test]
fn copy_link_puts_a_permalink_to_the_message_on_the_clipboard() {
    let (mut shell, _) = opened();

    let task = shell.update(Message::Timeline(TimelineMsg::CopyLink(EventId::new("$m1"))));

    assert_eq!(
        clipboard_writes(&mut shell, task),
        ["https://matrix.to/#/!general:example.org/$m1?via=example.org"]
    );
}

#[test]
fn a_rooms_menu_puts_a_link_to_it_on_the_clipboard() {
    let (mut shell, _) = opened();
    let general = photon_api::RoomId::new("!general:example.org");
    send(&mut shell, Message::RoomMenu(RoomMenuMsg::Open(general.clone())));
    assert!(shows(&shell, COPY_LINK), "the menu does not offer it");

    let task = shell.update(Message::RoomMenu(RoomMenuMsg::CopyLink(general)));

    assert!(!shows(&shell, COPY_LINK), "the menu stayed open");
    assert_eq!(
        clipboard_writes(&mut shell, task),
        ["https://matrix.to/#/!general:example.org?via=example.org"]
    );
}

#[test]
fn a_permalink_that_could_not_be_made_says_so() {
    let (mut shell, _) = opened();

    send(&mut shell, Message::PermalinkMade(Err(PermalinkFailed::Unreachable)));

    assert!(shows(&shell, PERMALINK_FAILED), "the failure is not shown");
}

/// [`opened`], with what another app or a second start asks.
fn asked() -> (Shell<FakeCore>, Arc<Mutex<Vec<String>>>, Asks) {
    let (shell, opened) = opened();
    let asks = Asks::default();
    (shell.with_asks(asks.clone()), opened, asks)
}

#[test]
fn a_link_from_another_app_opens_its_room() {
    let (mut shell, _, asks) = asked();
    asks.ask(Ask::Show);
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "in random"));

    asks.ask(Ask::Open("matrix:roomid/random:example.org".to_owned()));
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::CoreChanged);

    assert!(shows(&shell, "in random"), "the linked room did not open");
}

#[test]
fn a_web_link_from_another_app_is_not_passed_on() {
    let (mut shell, opened, asks) = asked();
    for link in ["https://a.org", "matrix:nothing", "javascript:alert(1)"] {
        asks.ask(Ask::Open(link.to_owned()));
        send(&mut shell, Message::CoreChanged);
        assert!(shows(&shell, LINK_REFUSED), "{link}");
    }
    assert!(opened.lock().unwrap_or_else(PoisonError::into_inner).is_empty());
}

#[test]
fn a_link_to_a_person_shows_their_card() {
    let (mut shell, opened, asks) = asked();
    asks.ask(Ask::Open("matrix:u/ann:example.org?action=chat".to_owned()));
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "@ann:example.org"), "no card from another app");

    let link = Arc::from("https://matrix.to/#/@dan:example.org");
    send(&mut shell, Message::Timeline(TimelineMsg::OpenLink(link)));
    assert!(shows(&shell, "@dan:example.org"), "no card from a message");
    assert!(opened.lock().unwrap_or_else(PoisonError::into_inner).is_empty());
}

#[test]
fn a_link_given_at_the_start_waits_for_the_sign_in() {
    let client = client().with_room(
        room(RANDOM, "Random"),
        vec![message_from_bob("r1", "in random")],
    );
    let asks = Asks::default();
    let mut shell = shell(client).with_asks(asks.clone());
    asks.ask(Ask::Open("matrix:roomid/random:example.org".to_owned()));
    send(&mut shell, Message::CoreChanged);

    support::sign_in(&mut shell);
    for _ in 0..3 {
        send(&mut shell, Message::CoreChanged);
    }

    assert!(shows(&shell, "in random"), "the link was forgotten");
}

#[test]
fn a_link_that_names_another_site_asks_first() {
    let (mut shell, opened) = opened();
    let ask = || {
        Message::LinkWarning(LinkWarningMsg::Ask {
            href: Arc::from("https://evil.example/login"),
            says: Arc::from("bank.com"),
        })
    };
    let went = || opened.lock().unwrap_or_else(PoisonError::into_inner).clone();

    send(&mut shell, ask());
    assert!(shows(&shell, "It reads bank.com, but it opens:"));
    assert!(shows(&shell, "https://evil.example/login"));
    click(&mut shell, LEAVE_IT);
    assert!(went().is_empty(), "it opened without a yes");
    assert!(!shows(&shell, OPEN_ANYWAY), "the card stayed");

    send(&mut shell, ask());
    click(&mut shell, OPEN_ANYWAY);
    assert_eq!(went(), ["https://evil.example/login"]);
}

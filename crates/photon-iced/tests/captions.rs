//! Captions in the iced call (spec 021 B16): the bar's control, its card, and the words.

mod support;

use std::sync::Arc;

use photon_core::FakeCore;
use photon_core::FakePort;
use photon_iced::shell::Message;
use photon_iced::shell::Shell;
use photon_platform::captions::CaptionNews;
use photon_platform::fake::FakeCaptioner;
use support::click;
use support::client;
use support::room;
use support::send;
use support::settle_shows;
use support::shell_with_port;
use support::shows;

const GENERAL: &str = "!general:example.org";

fn in_a_call(captioner: Option<&FakeCaptioner>) -> (Shell<FakeCore>, FakePort) {
    let client = client().with_room(room(GENERAL, "General"), Vec::new());
    let (mut shell, port) = shell_with_port(client);
    if let Some(captioner) = captioner {
        shell.core().use_speech_model(Arc::new(captioner.clone()), None);
    }
    support::sign_in(&mut shell);
    click(&mut shell, "General");
    click(&mut shell, "Voice call");
    settle_shows(&mut shell, "In the call.");
    (shell, port)
}

#[test]
fn what_is_said_shows_with_the_name_until_captions_are_off() {
    let captioner = FakeCaptioner::default();
    let (mut shell, _port) = in_a_call(Some(&captioner));
    click(&mut shell, "Captions");
    settle_shows(&mut shell, "Starting\u{2026}");
    captioner.tell(CaptionNews::Listening);
    captioner.tell(CaptionNews::Said {
        user_id: Arc::from("@bob:example.org"),
        text: "Hello there".to_owned(),
        ended: false,
    });
    send(&mut shell, Message::CoreChanged);
    assert!(shows(&shell, "bob") && shows(&shell, "Hello there"));
    click(&mut shell, "Captions");
    send(&mut shell, Message::CoreChanged);
    assert!(!shows(&shell, "Hello there"));
    assert!(!captioner.is_listening());
}

#[test]
fn the_card_says_what_is_fetched_before_it_is() {
    let captioner = FakeCaptioner::without_model(148_600_000);
    let (mut shell, port) = in_a_call(Some(&captioner));
    click(&mut shell, "Captions");
    assert!(shows(&shell, "Fetch 149 MB"));
    assert!(!captioner.is_listening());
    // The fake serves nothing, so the card says why and offers it again.
    click(&mut shell, "Fetch 149 MB");
    settle_shows(&mut shell, "Captions");
    click(&mut shell, "Captions");
    assert!(shows(&shell, "Fetch 149 MB"));
    drop(port);
}

#[test]
fn without_a_captioner_there_is_no_control() {
    let (shell, _port) = in_a_call(None);
    assert!(!shows(&shell, "Captions"));
}

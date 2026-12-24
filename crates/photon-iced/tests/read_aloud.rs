//! Reading a message aloud from its menu in the iced window, over the real core.

mod support;

use std::sync::Arc;

use photon_api::RoomId;
use photon_core::FakeCore;
use photon_iced::read_aloud::{READ_ALOUD, READING, STOP};
use photon_iced::shell::{Message, Shell};
use photon_iced::timeline::TimelineMsg;
use photon_platform::speech::{Speech, SpeechEnded};
use support::{click, client, message_from_bob, room, send, shell, shows};

const GENERAL: &str = "!general:example.org";

/// A voice that never gets to the end.
struct Slow;

impl Speech for Slow {
    fn say(&self, _: String, _: SpeechEnded) {}

    fn stop(&self) {}
}

fn with_open_menu(speech: bool) -> Shell<FakeCore> {
    let mut shell = shell(client().with_room(
        room(GENERAL, "General"),
        vec![message_from_bob("m1", "hello")],
    ));
    if speech {
        shell.core().use_speech(Arc::new(Slow));
    }
    support::sign_in(&mut shell);
    send(&mut shell, Message::CoreChanged);
    send(&mut shell, Message::OpenRoom(RoomId::new(GENERAL)));
    send(&mut shell, Message::CoreChanged);
    let menu = TimelineMsg::ToggleMenu(Arc::from("m1"));
    send(&mut shell, Message::Timeline(menu));
    shell
}

#[test]
fn the_menu_reads_a_message_and_the_bar_stops_it() {
    let mut shell = with_open_menu(true);
    click(&mut shell, READ_ALOUD);
    assert!(shows(&shell, READING), "nothing says that it is read");
    click(&mut shell, STOP);
    assert!(!shows(&shell, READING), "the bar stayed");
}

#[test]
fn without_a_voice_it_is_not_offered() {
    let shell = with_open_menu(false);
    assert!(!shows(&shell, READ_ALOUD));
}

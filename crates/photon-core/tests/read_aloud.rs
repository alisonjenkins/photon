//! Reading a message aloud through `ReadAloudApi`, with a voice that only writes down.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::sync::{Arc, Mutex};

use photon_api::app_lock::{AppLockApi, PinChange, PinEntry};
use photon_api::{EventId, RoomId};
use photon_api::read_aloud::{InFront, ReadAloudApi, ReadAloudFailure};
use photon_api::room_window::RoomWindowApi;
use photon_api::rooms::RoomsApi;
use photon_api::session::{Password, Session, SessionApi, SignedIn};
use photon_api::thread_window::ThreadWindowApi;
use photon_api::timeline::TimelineApi;
use photon_client::{ItemBody, TimelineItem};
use photon_core::FakeCore;
use photon_platform::fake::FakeSecretStore;
use photon_platform::speech::{Speech, SpeechEnded, SpeechError};
use support::{block_on, fake_client, fake_core, message_from_other, room_summary, signed_in_core};

const GENERAL: &str = "!general:example.org";

#[derive(Default)]
struct Voice {
    said: Mutex<Vec<String>>,
    ends: Mutex<Vec<SpeechEnded>>,
    stops: Mutex<usize>,
}

impl Speech for Voice {
    fn say(&self, text: String, ended: SpeechEnded) {
        self.said.lock().expect("said").push(text);
        self.ends.lock().expect("ends").push(ended);
    }

    fn stop(&self) {
        let mut stops = self.stops.lock().expect("stops");
        *stops = stops.saturating_add(1);
    }
}

impl Voice {
    /// The oldest reading not yet ended ends like this.
    fn end(&self, how: Result<(), SpeechError>) {
        let ended = self.ends.lock().expect("ends").remove(0);
        ended(how);
    }
}

fn in_general() -> (FakeCore, Arc<Voice>, Session<SignedIn>) {
    let client = fake_client().with_room(
        room_summary(GENERAL),
        vec![
            message_from_other("one", "lunch? https://example.org/a/long/menu at noon"),
            message_from_other("two", "or later"),
            formatted("three", "yes", "<p>no, <b>never</b></p><p>see https://example.org/a</p>"),
        ],
    );
    let (core, session) = signed_in_core(&client);
    core.show_room(Some(GENERAL));
    block_on(core.open_room(&session, RoomId::new(GENERAL))).expect("the room opens");
    core.pump();
    let voice = Arc::new(Voice::default());
    core.use_speech(Arc::<Voice>::clone(&voice));
    (core, voice, session)
}

/// A message whose plain body is `body` and which shows `html`.
fn formatted(id: &str, body: &str, html: &str) -> TimelineItem {
    let mut item = message_from_other(id, body);
    if let ItemBody::Event(event) = &mut item.body {
        event.formatted = Some(html.into());
    }
    item
}

fn reading(core: &FakeCore) -> Option<String> {
    let vm = core.read_aloud().snapshot();
    vm.reading.as_ref().map(ToString::to_string)
}

#[test]
fn a_message_is_read_with_its_sender_and_without_its_addresses() {
    let (core, voice, _session) = in_general();
    core.read_message(&EventId::new("$one"));
    assert_eq!(reading(&core).as_deref(), Some("$one"));
    let said = voice.said.lock().expect("said").clone();
    assert!(said.iter().eq(["Bob: lunch? link at noon"]), "{said:?}");
    voice.end(Ok(()));
    assert_eq!(reading(&core), None);
}

#[test]
fn a_message_is_read_as_it_shows() {
    let (core, voice, _session) = in_general();
    core.read_message(&EventId::new("$three"));
    let said = voice.said.lock().expect("said").clone();
    assert!(said.iter().eq(["Bob: no, never\nsee link\n"]), "{said:?}");
}

#[test]
fn another_message_takes_over_and_the_first_ones_end_does_not_end_it() {
    let (core, voice, _session) = in_general();
    core.read_message(&EventId::new("$one"));
    core.read_message(&EventId::new("$two"));
    voice.end(Ok(()));
    assert_eq!(reading(&core).as_deref(), Some("$two"));
    core.stop_reading();
    assert_eq!(reading(&core), None);
    assert_eq!(*voice.stops.lock().expect("stops"), 1);
}

#[test]
fn a_computer_without_a_voice_is_said_until_it_is_put_away() {
    let (core, voice, _session) = in_general();
    core.read_message(&EventId::new("$one"));
    voice.end(Err(SpeechError::NoService));
    let failure = || core.read_aloud().snapshot().failure;
    assert_eq!(failure(), Some(ReadAloudFailure::NoService));
    core.stop_reading();
    assert_eq!(failure(), None);
}

#[test]
fn it_is_offered_only_with_a_voice() {
    let core = fake_core(&fake_client());
    assert!(!core.read_aloud().snapshot().offered);
    core.use_speech(Arc::new(Voice::default()));
    assert!(core.read_aloud().snapshot().offered);
}

#[test]
fn locking_photon_stops_it() {
    let (core, voice, _session) = in_general();
    core.use_lock_store(Arc::new(FakeSecretStore::default()));
    core.ask_pin(PinChange::Set);
    let entry = PinEntry {
        current: Password::new(String::new()),
        new: Password::new("2468".to_owned()),
        repeat: Password::new("2468".to_owned()),
    };
    block_on(core.save_pin(entry).expect("the PIN is taken"));
    core.read_message(&EventId::new("$one"));
    assert!(core.lock_app());
    assert_eq!(reading(&core), None);
    assert_eq!(*voice.stops.lock().expect("stops"), 1);
}

fn arrive(core: &FakeCore, items: impl IntoIterator<Item = TimelineItem>) {
    for item in items {
        core.port().deliver(GENERAL, item);
    }
    core.pump();
}

#[test]
fn what_others_say_is_new_once() {
    let (core, _voice, _session) = in_general();
    assert_eq!(core.newly_said(Some(InFront::Main)), [""; 0], "the room was just opened");

    arrive(&core, [message_from_other("four", "on my way"), message_from_other("five", "two minutes")]);

    assert_eq!(core.newly_said(Some(InFront::Main)), ["Bob: on my way", "Bob: two minutes"]);
    assert_eq!(core.newly_said(Some(InFront::Main)), [""; 0]);
}

#[test]
fn what_a_spoiler_hides_is_not_said() {
    let (core, _voice, _session) = in_general();
    let _ = core.newly_said(Some(InFront::Main));
    let html = "<p>so <span data-mx-spoiler=\"the end\">the <b>butler</b></span> did it</p>\
                <blockquote><span data-mx-spoiler>a gardener</span></blockquote>";
    arrive(&core, [formatted("four", "a spoiler", html)]);
    let said = core.newly_said(Some(InFront::Main)).concat();
    assert!(said.contains("so Spoiler: the end did it"), "{said}");
    assert!(!said.contains("butler") && !said.contains("gardener"), "{said}");
}

#[test]
fn own_messages_are_not_new() {
    let (core, _voice, session) = in_general();
    let _ = core.newly_said(Some(InFront::Main));
    let mut own = message_from_other("four", "coming");
    if let ItemBody::Event(event) = &mut own.body {
        let user = core.session().snapshot().user.clone().expect("signed in").user_id;
        event.sender.user_id = user.to_string();
    }
    arrive(&core, [own, message_from_other("five", "good")]);
    assert_eq!(core.newly_said(Some(InFront::Main)), ["Bob: good"]);
    drop(session);
}

#[test]
fn many_new_messages_are_only_counted() {
    let (core, _voice, _session) = in_general();
    let _ = core.newly_said(Some(InFront::Main));
    arrive(&core, (0..4).map(|n| message_from_other(&format!("more{n}"), "so much")));
    assert_eq!(core.newly_said(Some(InFront::Main)), ["4 new messages"]);
}

#[test]
fn what_comes_in_behind_is_not_said_later() {
    let (core, _voice, _session) = in_general();
    let _ = core.newly_said(None);
    arrive(&core, [message_from_other("four", "on my way")]);
    assert_eq!(core.newly_said(Some(InFront::Room)), [""; 0], "it is not in that window");
    assert_eq!(core.newly_said(Some(InFront::Main)), [""; 0]);
}

/// "lunch?" of [`in_general`] has its thread open, with nobody's reply in it yet.
fn in_its_thread(core: &FakeCore, session: &Session<SignedIn>) {
    block_on(core.open_thread(session, &EventId::new("$one"))).expect("the thread opens");
    core.pump();
}

fn reply(core: &FakeCore, id: &str, body: &str) {
    core.port().deliver_reply(GENERAL, "$one", message_from_other(id, body));
    core.pump();
}

#[test]
fn a_reply_in_the_open_thread_is_new_and_not_what_the_room_behind_it_says() {
    let (core, _voice, session) = in_general();
    in_its_thread(&core, &session);
    assert_eq!(core.newly_said(Some(InFront::Main)), [""; 0], "the thread was just opened");

    arrive(&core, [message_from_other("four", "elsewhere")]);
    reply(&core, "r1", "noon is fine");

    assert_eq!(core.newly_said(Some(InFront::Main)), ["Bob: noon is fine"]);
    core.close_thread();
    core.pump();
    assert_eq!(core.newly_said(Some(InFront::Main)), [""; 0]);
}

#[test]
fn a_thread_in_its_own_window_is_said_there() {
    let (core, _voice, session) = in_general();
    in_its_thread(&core, &session);
    assert!(core.keep_thread());
    let _ = core.newly_said(None);

    reply(&core, "r1", "noon is fine");

    assert_eq!(core.newly_said(Some(InFront::Thread)), ["Bob: noon is fine"]);
}

#[test]
fn a_room_in_its_own_window_is_said_there() {
    let (core, _voice, _session) = in_general();
    assert!(core.keep_open_room());
    let _ = core.newly_said(None);

    arrive(&core, [message_from_other("four", "on my way")]);

    assert_eq!(core.newly_said(Some(InFront::Room)), ["Bob: on my way"]);
}

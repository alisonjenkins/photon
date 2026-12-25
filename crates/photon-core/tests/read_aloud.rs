//! Reading a message aloud through `ReadAloudApi`, with a voice that only writes down.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

mod support;

use std::sync::{Arc, Mutex};

use photon_api::app_lock::{AppLockApi, PinChange, PinEntry};
use photon_api::{EventId, RoomId};
use photon_api::read_aloud::{ReadAloudApi, ReadAloudFailure};
use photon_api::rooms::RoomsApi;
use photon_api::session::{Password, Session, SignedIn};
use photon_api::timeline::TimelineApi;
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

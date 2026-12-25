//! Voice messages written out as text (spec 021 M6), over a writer that hears nothing itself.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use photon_api::media::MediaKey;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SignedIn;
use photon_api::timeline::TimelineApi;
use photon_api::voice_texts::VoiceText;
use photon_api::voice_texts::VoiceTextsApi;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::Media;
use photon_core::Core;
use photon_core::FakeCore;
use photon_core::FakePort;
use photon_core::client_port::RoomsPort;
use photon_platform::fake::FakeCaptioner;
use photon_platform::voice_player::VoiceClip;
use photon_platform::voice_player::VoiceRun;
use photon_platform::voice_writer::TellWords;
use photon_platform::voice_writer::VoiceWords;
use photon_platform::voice_writer::VoiceWriter;
use support::SECRET;
use support::USER;
use support::block_on;
use support::fake_client;
use support::message_from_other;
use support::room_summary;
use support::signed_in;

const ROOM: &str = "!voice:example.org";
const HELLO: &str = "mxc://example.org/hello";
const OTHER: &str = "mxc://example.org/other";

type Writing = (VoiceClip, TellWords, Box<dyn Fn() -> bool + Send>);

/// Keeps what it was asked to write, for the test to tell of.
#[derive(Default)]
struct Writer(Mutex<Vec<Writing>>);

impl VoiceWriter for Writer {
    fn write(&self, clip: VoiceClip, tell: TellWords) -> VoiceRun {
        let run = VoiceRun::default();
        let stopped = Box::new(run.stopped());
        self.0.lock().expect("not poisoned").push((clip, tell, stopped));
        run
    }
}

impl Writer {
    fn with<T>(&self, at: usize, with: impl FnOnce(&Writing) -> T) -> T {
        with(self.0.lock().expect("not poisoned").get(at).expect("it is written"))
    }

    fn says(&self, at: usize, words: VoiceWords) {
        let tell = self.with(at, |writing| Arc::clone(&writing.1));
        tell(words);
    }

    fn stopped(&self, at: usize) -> bool {
        self.with(at, |writing| (writing.2)())
    }

    fn count(&self) -> usize {
        self.0.lock().expect("not poisoned").len()
    }
}

/// One Ogg page holding `packet`.
fn page(packet: &[u8]) -> Vec<u8> {
    let mut page = b"OggS\0".to_vec();
    page.extend_from_slice(&[0; 21]);
    page.push(1);
    page.push(u8::try_from(packet.len()).expect("a short packet"));
    page.extend_from_slice(packet);
    page
}

/// A voice message of five packets of 60 ms.
fn ogg() -> Vec<u8> {
    let head = page(b"OpusHead\x01\x01\0\0\x80\xbb\0\0\0\0\0");
    let sound = page(&[3 << 3, 1, 2]).repeat(5);
    [head, page(b"OpusTags"), sound].concat()
}

struct World {
    core: FakeCore,
    port: FakePort,
    writer: Arc<Writer>,
    session: Session<SignedIn>,
}

/// A room open on two voice messages, of which the second is damaged.
fn opened(captioner: FakeCaptioner) -> World {
    let client = fake_client();
    let items = [HELLO, OTHER].map(|key| {
        let mut item = message_from_other(key, "");
        if let ItemBody::Event(event) = &mut item.body {
            event.content = ItemContent::Voice {
                name: "Voice message.ogg".to_owned(),
                size: Some(9),
                media: Media::plain(key),
                length: Some(Duration::from_secs(5)),
                loudness: vec![0, 1024],
            };
        }
        item
    });
    drop(client.clone().with_room(room_summary(ROOM), items.into()));
    client.set_media(HELLO, ogg());
    client.set_media(OTHER, b"no sound".to_vec());
    let port = FakePort::new(client);
    let (core, entry) = Core::new(port.clone());
    let session = signed_in(&core, entry, USER, SECRET);
    block_on(core.port().open_room(ROOM.to_owned())).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    let writer = Arc::new(Writer::default());
    core.use_speech_model(Arc::new(captioner), Some(Arc::<Writer>::clone(&writer)));
    World {
        core,
        port,
        writer,
        session,
    }
}

impl World {
    fn write(&self, key: &str, fetch: bool) {
        block_on(self.core.write_out_voice(&MediaKey::new(key), fetch));
    }

    fn text(&self, key: &str) -> Option<VoiceText> {
        let shown = self.core.voice_texts().snapshot();
        shown.texts.get(&MediaKey::new(key)).cloned()
    }
}

#[test]
fn the_words_come_as_they_are_written_until_the_message_is_done() {
    let world = opened(FakeCaptioner::default());
    assert!(world.core.voice_texts().snapshot().offered);
    world.write(HELLO, false);
    assert_eq!(world.text(HELLO), Some(VoiceText::Writing("".into())));
    let lasts = world.writer.with(0, |writing| writing.0.lasts());
    assert_eq!(lasts, Duration::from_millis(300));
    world.writer.says(0, VoiceWords::SoFar("Hello".to_owned()));
    assert_eq!(world.text(HELLO), Some(VoiceText::Writing("Hello".into())));
    // Asked again it goes on, and is not begun anew.
    world.write(HELLO, false);
    world.writer.says(0, VoiceWords::All("Hello there.".to_owned()));
    assert_eq!(world.text(HELLO), Some(VoiceText::Written("Hello there.".into())));
    world.write(HELLO, false);
    assert_eq!(world.writer.count(), 1);
}

#[test]
fn hiding_a_text_stops_the_writing_and_late_words_are_not_shown() {
    let world = opened(FakeCaptioner::default());
    world.write(HELLO, false);
    assert!(!world.writer.stopped(0));
    world.core.hide_voice_text(&MediaKey::new(HELLO));
    assert!(world.writer.stopped(0));
    world.writer.says(0, VoiceWords::SoFar("Late".to_owned()));
    assert_eq!(world.text(HELLO), None);
    world.write(HELLO, false);
    world.writer.says(0, VoiceWords::SoFar("Late".to_owned()));
    assert_eq!(world.text(HELLO), Some(VoiceText::Writing("".into())));
}

#[test]
fn the_model_is_fetched_only_once_the_user_agrees() {
    let world = opened(FakeCaptioner::without_model(8));
    world.port.serve_file(vec![0; 8]);
    world.write(HELLO, false);
    assert_eq!(world.text(HELLO), Some(VoiceText::NeedsModel { bytes: 8 }));
    assert_eq!(world.writer.count(), 0);
    world.write(HELLO, true);
    assert_eq!(world.text(HELLO), Some(VoiceText::Writing("".into())));
    assert_eq!(world.writer.count(), 1);
    // The captions of calls have the model with it.
    let captions = photon_api::captions::CaptionsApi::captions(&world.core).snapshot();
    assert_eq!(captions.to_fetch, 0);
}

#[test]
fn what_does_not_work_is_said_and_can_be_tried_again() {
    let world = opened(FakeCaptioner::without_model(8));
    let failed = |key| matches!(world.text(key), Some(VoiceText::Failed { .. }));
    world.port.serve_file(vec![0; 7]);
    world.write(HELLO, true);
    assert!(failed(HELLO), "the model is not whole");
    world.port.serve_file(vec![0; 8]);
    world.write(HELLO, true);
    world.writer.says(0, VoiceWords::Failed { reason: "tired".to_owned() });
    assert!(failed(HELLO));
    world.write(HELLO, false);
    assert_eq!(world.writer.count(), 2);
    world.write(OTHER, false);
    assert!(failed(OTHER), "the message is damaged");
}

#[test]
fn nothing_is_left_of_the_texts_after_signing_out() {
    let world = opened(FakeCaptioner::default());
    world.write(HELLO, false);
    let World { core, session, writer, .. } = world;
    drop(block_on(core.sign_out(session)));
    assert!(writer.stopped(0));
    assert!(core.voice_texts().snapshot().texts.is_empty());
}

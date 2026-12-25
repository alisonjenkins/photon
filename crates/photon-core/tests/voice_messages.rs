//! Playing voice messages, over a player that plays nothing.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use photon_api::media::MediaKey;
use photon_api::timeline::Attachment;
use photon_api::timeline::TimelineApi;
use photon_api::voice_messages::VoiceMessagesApi;
use photon_api::voice_messages::VoiceSpeed;
use photon_api::voice_messages::VoiceState;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::Media;
use photon_client::fake::FakeClient;
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use photon_platform::voice_player::HowToPlay;
use photon_platform::voice_player::TellVoice;
use photon_platform::voice_player::VoiceClip;
use photon_platform::voice_player::VoicePlayer;
use photon_platform::voice_player::VoiceProgress;
use photon_platform::voice_player::VoiceRun;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::lock_photon;
use support::message_from_other;
use support::room_summary;

const ROOM: &str = "!voice:example.org";
const HELLO: &str = "mxc://example.org/hello";
const OTHER: &str = "mxc://example.org/other";

struct Played {
    lasts: Duration,
    how: HowToPlay,
    tell: TellVoice,
    stopped: Box<dyn Fn() -> bool + Send>,
}

/// Keeps what it was asked to play, for the test to tell of.
#[derive(Default)]
struct Recorder(Mutex<Vec<Played>>);

impl VoicePlayer for Recorder {
    fn play(&self, clip: VoiceClip, how: HowToPlay, tell: TellVoice) -> VoiceRun {
        let run = VoiceRun::default();
        self.0.lock().expect("not poisoned").push(Played {
            lasts: clip.lasts(),
            how,
            tell,
            stopped: Box::new(run.stopped()),
        });
        run
    }
}

impl Recorder {
    /// Do `with` to the playing asked for `at`th.
    fn with<T>(&self, at: usize, with: impl FnOnce(&Played) -> T) -> T {
        let played = self.0.lock().expect("not poisoned");
        with(played.get(at).expect("it was played"))
    }

    fn tell(&self, at: usize, progress: VoiceProgress) {
        let tell = self.with(at, |played| Arc::clone(&played.tell));
        tell(progress);
    }

    fn stopped(&self, at: usize) -> bool {
        self.with(at, |played| (played.stopped)())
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

/// A voice message of `count` packets of 60 ms.
fn ogg(count: usize) -> Vec<u8> {
    let head = page(b"OpusHead\x01\x01\0\0\x80\xbb\0\0\0\0\0");
    let mut file = [head, page(b"OpusTags")].concat();
    for _ in 0..count {
        file.extend(page(&[3 << 3, 1, 2]));
    }
    file
}

fn opened() -> (FakeCore, FakeClient, Arc<Recorder>) {
    let client = fake_client();
    let core = fake_core(&client);
    let _ = fresh_signed_in(&core);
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
    let _ = client
        .clone()
        .with_room(room_summary(ROOM), items.into())
        .with_room(room_summary("!else:example.org"), Vec::new());
    client.set_media(HELLO, ogg(50));
    client.set_media(OTHER, ogg(10));
    show(&core, ROOM);
    let player = Arc::new(Recorder::default());
    core.use_voice_player(Arc::<Recorder>::clone(&player));
    (core, client, player)
}

fn show(core: &FakeCore, room: &str) {
    block_on(core.port().open_room(room.to_owned())).expect("the room opens");
    core.show_room(Some(room));
    core.pump();
}

fn play(core: &FakeCore, key: &str, from: Option<Duration>) {
    block_on(core.play_voice(&MediaKey::new(key), from));
}

/// What is in hand: its state and how far it is.
fn now(core: &FakeCore) -> Option<(VoiceState, Duration)> {
    let playing = core.voice_playing().snapshot();
    playing.as_ref().as_ref().map(|now| (now.state, now.at))
}

const fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

#[test]
fn a_voice_message_is_a_row_with_its_length_and_shape() {
    let (core, _client, _player) = opened();
    let shown = core.timeline().snapshot();
    let row = shown.rows.first().expect("a row");
    assert_eq!(&*row.body, "Voice message");
    let Some(Attachment::Voice {
        length, loudness, ..
    }) = &row.attachment
    else {
        panic!("it is no voice message: {:?}", row.attachment);
    };
    assert_eq!(*length, Some(Duration::from_secs(5)));
    let shares: Vec<bool> = loudness.iter().map(|step| step.share() > 0.5).collect();
    assert_eq!(shares, [false, true]);
}

#[test]
fn it_loads_plays_and_is_done_at_its_end() {
    let (core, _client, player) = opened();
    let asked = core.play_voice(&MediaKey::new(HELLO), None);
    assert_eq!(now(&core), Some((VoiceState::Loading, ms(0))));
    block_on(asked);
    assert_eq!(now(&core), Some((VoiceState::Playing, ms(0))));
    let playing = core.voice_playing().snapshot();
    let length = playing.as_ref().as_ref().and_then(|now| now.length);
    assert_eq!(length, Some(ms(3_000)), "as long as it is, not as was said");
    assert_eq!(player.with(0, |played| played.lasts), ms(3_000));
    player.tell(0, VoiceProgress::At(ms(400)));
    assert_eq!(now(&core), Some((VoiceState::Playing, ms(400))));
    player.tell(0, VoiceProgress::Ended);
    assert_eq!(now(&core), None);
}

#[test]
fn it_goes_on_from_where_it_was_paused_or_from_where_it_is_asked() {
    let (core, _client, player) = opened();
    play(&core, HELLO, None);
    player.tell(0, VoiceProgress::At(ms(1_200)));
    core.pause_voice();
    assert!(player.stopped(0));
    // What the player had yet to say changes nothing.
    player.tell(0, VoiceProgress::Ended);
    assert_eq!(now(&core), Some((VoiceState::Paused, ms(1_200))));
    play(&core, HELLO, None);
    assert_eq!(player.with(1, |played| played.how.from), ms(1_200));
    play(&core, HELLO, Some(ms(300)));
    assert!(player.stopped(1));
    assert_eq!(player.with(2, |played| played.how.from), ms(300));
    assert_eq!(now(&core), Some((VoiceState::Playing, ms(300))));
}

#[test]
fn another_message_or_another_room_stops_it() {
    let (core, _client, player) = opened();
    play(&core, HELLO, None);
    play(&core, OTHER, None);
    assert!(player.stopped(0));
    core.show_room(Some(ROOM));
    assert!(!player.stopped(1), "the same room was shown again");
    show(&core, "!else:example.org");
    assert!(player.stopped(1));
    assert_eq!(now(&core), None);
}

#[test]
fn pausing_while_it_loads_gives_it_up() {
    let (core, _client, player) = opened();
    let asked = core.play_voice(&MediaKey::new(HELLO), None);
    core.pause_voice();
    block_on(asked);
    assert_eq!(player.count(), 0);
    assert_eq!(now(&core), Some((VoiceState::Paused, ms(0))));
    play(&core, HELLO, None);
    assert_eq!(player.count(), 1);
}

#[test]
fn one_that_cannot_be_fetched_read_or_played_says_so() {
    let (core, client, player) = opened();
    client.set_media(OTHER, b"not a voice message".to_vec());
    for key in [OTHER, "mxc://example.org/gone"] {
        play(&core, key, None);
        assert_eq!(now(&core), Some((VoiceState::Failed, ms(0))), "{key}");
    }
    assert_eq!(player.count(), 0);
    play(&core, HELLO, None);
    player.tell(0, VoiceProgress::Failed);
    assert_eq!(now(&core), Some((VoiceState::Failed, ms(0))));
    assert!(player.stopped(0));
    play(&core, HELLO, None);
    assert_eq!(now(&core), Some((VoiceState::Playing, ms(0))));
}

#[test]
fn another_speed_goes_on_from_where_it_is_and_is_kept() {
    let (core, _client, player) = opened();
    play(&core, HELLO, None);
    let how = |at| player.with(at, |played| (played.how.from, played.how.speed));
    assert_eq!(how(0), (ms(0), 1.0));
    player.tell(0, VoiceProgress::At(ms(600)));
    core.set_voice_speed(VoiceSpeed::Double);
    assert!(player.stopped(0));
    assert_eq!(how(1), (ms(600), 2.0));
    assert_eq!(now(&core), Some((VoiceState::Playing, ms(600))));
    // What the stopped one still says is not heard.
    player.tell(0, VoiceProgress::Ended);
    assert_eq!(now(&core), Some((VoiceState::Playing, ms(600))));

    core.pause_voice();
    core.set_voice_speed(VoiceSpeed::Faster);
    assert_eq!(player.count(), 2, "a paused one stays paused");
    assert_eq!(*core.voice_speed().snapshot(), VoiceSpeed::Faster);
    play(&core, HELLO, None);
    assert_eq!(how(2), (ms(600), 1.5));
    // Read anew from the settings, as the next start does.
    core.use_voice_player(Arc::<Recorder>::clone(&player));
    assert_eq!(*core.voice_speed().snapshot(), VoiceSpeed::Faster);
}

#[test]
fn the_next_voice_message_plays_once_one_was_heard() {
    let (core, client, player) = opened();
    let port = photon_core::FakePort::new(client);
    core.calls()
        .wire(Arc::new(port.call_builder()), support::spawn_here());
    play(&core, HELLO, Some(ms(500)));
    player.tell(0, VoiceProgress::Ended);
    support::settle();
    let playing = core.voice_playing().snapshot();
    let key = playing.as_ref().as_ref().map(|now| now.key.as_str().to_owned());
    assert_eq!(key.as_deref(), Some(OTHER));
    player.with(1, |played| assert_eq!(played.how.from, ms(0)));
    // Nothing comes after the last one.
    player.tell(1, VoiceProgress::Ended);
    support::settle();
    assert_eq!((player.count(), now(&core)), (2, None));
}

#[test]
fn locking_photon_pauses_it() {
    let (core, _client, player) = opened();
    play(&core, HELLO, None);
    player.tell(0, VoiceProgress::At(ms(400)));
    lock_photon(&core);
    assert!(player.stopped(0));
    assert_eq!(now(&core), Some((VoiceState::Paused, ms(400))));
}

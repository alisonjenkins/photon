//! This device's player beside the video shown to the call (spec 021 B23).
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;

use photon_api::EventId;
use photon_api::RoomId;
use photon_api::calls::{Call, CallApi, Joined};
use photon_api::media::MediaKey;
use photon_api::ringing::CallKind;
use photon_api::session::{Session, SignedIn};
use photon_api::timeline::{Attachment, TimelineApi};
use photon_api::videos::VideosApi;
use photon_api::voice_messages::VoiceState;
use photon_api::watch_together::{SharedFile, WatchTogetherApi};
use photon_client::{ItemBody, ItemContent, Media};
use photon_core::call::watch_together::{WatchRequest, WatchStatus};
use photon_core::client_port::RoomsPort;
use photon_core::{Core, FakeCallCommand, FakeCore, FakePort};
use photon_matrixrtc::watch_word::Showing;
use photon_platform::FrameSlot;
use photon_platform::video_player::{VideoClip, VideoPlayer};
use photon_platform::voice_player::{TellVoice, VoiceProgress, VoiceRun};
use support::{
    SECRET, USER, block_on, fake_client, message_from_other, room_summary, settle, signed_in,
    spawn_here,
};

const ROOM: &str = "!room:example.org";
const OTHER_ROOM: &str = "!else:example.org";
const CLIP: &str = "mxc://example.org/clip";
const VIDEO: &str = "$video";
const HOST: &str = "@amy:example.org";
const FILE: &[u8] = include_bytes!("data/small.mp4");

/// Keeps where it was asked to play from, and how to tell of its progress.
#[derive(Default)]
struct Recorder(Mutex<Vec<(Duration, TellVoice)>>);

impl VideoPlayer for Recorder {
    fn play(&self, _: VideoClip, from: Duration, _: FrameSlot, tell: TellVoice) -> VoiceRun {
        self.0.lock().expect("not poisoned").push((from, tell));
        VoiceRun::default()
    }
}

struct World {
    core: FakeCore,
    port: FakePort,
    session: Session<SignedIn>,
    player: Arc<Recorder>,
}

impl World {
    fn new() -> Self {
        let mut video = message_from_other("video", "");
        if let ItemBody::Event(event) = &mut video.body {
            event.content = ItemContent::Video {
                name: "clip.mp4".to_owned(),
                caption: None,
                size: Some(9),
                media: Media::plain(CLIP),
                width: Some(64),
                height: Some(48),
                length: Some(Duration::from_secs(1)),
            };
        }
        let said = message_from_other("said", "Hello");
        let client = fake_client()
            .with_room(room_summary(ROOM), vec![video, said])
            .with_room(room_summary(OTHER_ROOM), Vec::new());
        client.set_media(CLIP, FILE.to_vec());
        let port = FakePort::new(client);
        let (core, entry) = Core::new(port.clone());
        core.calls()
            .wire(Arc::new(port.call_builder()), spawn_here());
        let player = Arc::new(Recorder::default());
        core.use_video_player(Arc::<Recorder>::clone(&player));
        let session = signed_in(&core, entry, USER, SECRET);
        let world = Self {
            core,
            port,
            session,
            player,
        };
        world.open(ROOM);
        world
    }

    fn open(&self, room: &str) {
        block_on(self.port.open_room(room.to_owned())).expect("the room opens");
        self.core.show_room(Some(room));
        self.core.pump();
    }

    fn join(&self) -> Call<Joined> {
        let call = block_on(self.core.join(
            &self.session,
            self.core.idle_call(),
            RoomId::new(ROOM),
            CallKind::Voice,
        ))
        .unwrap_or_else(|failed| panic!("the fake call joins: {}", failed.failure));
        settle();
        call
    }

    /// The call says that a video is shown, as its `turn`th change.
    fn shown(&self, turn: u64, joined: bool, playing: bool, at: u64) {
        self.showing(VIDEO, turn, joined, playing, at);
    }

    fn showing(&self, event_id: &str, turn: u64, joined: bool, playing: bool, at: u64) {
        self.publish(Some(WatchStatus {
            showing: Showing {
                event_id: event_id.to_owned(),
                playing,
                at: Duration::from_millis(at),
            },
            turn,
            host: HOST.to_owned(),
            hosting: false,
            joined,
        }));
    }

    fn publish(&self, together: Option<WatchStatus>) {
        let (_, mut detail) = self.core.calls().detail();
        detail.together = together;
        self.core.calls().publish_detail(detail);
        settle();
    }

    /// Waits until the video in hand is `state`: its file is read on another thread.
    fn until(&self, state: Option<VoiceState>) {
        let end = Instant::now()
            .checked_add(Duration::from_secs(10))
            .expect("a time");
        while self.state() != state {
            assert!(Instant::now() < end, "it stays {:?}", self.state());
            settle();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn state(&self) -> Option<VoiceState> {
        let playing = self.core.video_playing().snapshot();
        playing.as_ref().as_ref().map(|now| now.state)
    }

    /// Where each playing started, in tenths of a second.
    fn started(&self) -> Vec<u128> {
        let played = self.player.0.lock().expect("not poisoned");
        let tenth = |(from, _): &(Duration, TellVoice)| from.as_millis().div_euclid(100);
        played.iter().map(tenth).collect()
    }

    fn tell(&self, progress: VoiceProgress) {
        let last = self.player.0.lock().expect("not poisoned").last().cloned();
        let (_, tell) = last.expect("it plays");
        tell(progress);
    }

    /// What was asked of the call about watching together.
    fn asked(&self) -> Vec<WatchRequest> {
        settle();
        let of = |command| match command {
            FakeCallCommand::WatchTogether(wants) => Some(wants),
            _ => None,
        };
        self.port.call_commands().into_iter().filter_map(of).collect()
    }
}

fn shows(playing: bool, at: u64) -> WatchRequest {
    WatchRequest::Show(Showing {
        event_id: VIDEO.to_owned(),
        playing,
        at: Duration::from_millis(at),
    })
}

#[test]
fn a_shown_video_is_named_and_is_not_fetched_before_this_user_watches() {
    let world = World::new();
    let _call = world.join();
    world.shown(1, false, true, 0);
    let vm = world.core.watching_together().snapshot();
    let vm = vm.as_ref().as_ref().expect("it is shown");
    assert_eq!(vm.host.as_str(), HOST);
    assert!(matches!(
        &vm.file,
        SharedFile::Ready(Attachment::Video { name, .. }) if &**name == "clip.mp4"
    ));
    assert_eq!(world.state(), None);
    world.publish(None);
    assert!(world.core.watching_together().snapshot().is_none());
}

#[test]
fn once_watched_it_plays_from_where_the_others_are_and_stops_with_the_watching() {
    let world = World::new();
    let _call = world.join();
    world.shown(1, true, true, 500);
    world.until(Some(VoiceState::Playing));
    let started = world.started();
    assert!(matches!(started[..], [5..=9]), "it started at {started:?}");
    world.shown(1, false, true, 500);
    assert_eq!(world.state(), None);
}

#[test]
fn a_waiting_video_is_fetched_and_plays_when_somebody_plays_it() {
    let world = World::new();
    let _call = world.join();
    world.shown(1, true, false, 200);
    world.until(Some(VoiceState::Paused));
    assert!(world.started().is_empty());
    world.shown(2, true, true, 200);
    assert_eq!(world.state(), Some(VoiceState::Playing));
    assert!(matches!(world.started()[..], [2..=5]));
    world.shown(3, true, false, 400);
    assert_eq!(world.state(), Some(VoiceState::Paused));
    let playing = world.core.video_playing().snapshot();
    let at = playing.as_ref().as_ref().map(|now| now.at);
    assert_eq!(at, Some(Duration::from_millis(400)));
}

#[test]
fn what_the_user_does_to_it_goes_to_everybody_and_does_not_start_it_anew_here() {
    let world = World::new();
    let _call = world.join();
    world.shown(1, true, false, 0);
    world.until(Some(VoiceState::Paused));
    let key = MediaKey::new(CLIP);
    block_on(world.core.play_video(&key, None));
    assert_eq!(world.asked(), [shows(true, 0)]);
    world.shown(2, true, true, 0);
    assert_eq!(world.started().len(), 1);
    world.tell(VoiceProgress::At(Duration::from_millis(300)));
    world.core.pause_video();
    assert_eq!(world.asked(), [shows(true, 0), shows(false, 300)]);
    block_on(world.core.play_video(&key, Some(Duration::from_millis(700))));
    assert_eq!(world.asked().last(), Some(&shows(true, 700)));
}

#[test]
fn a_video_watched_alone_is_nobody_elses_business() {
    let world = World::new();
    let _call = world.join();
    world.shown(1, false, true, 0);
    block_on(world.core.play_video(&MediaKey::new(CLIP), None));
    world.core.pause_video();
    assert!(world.asked().is_empty());
    assert_eq!(world.state(), Some(VoiceState::Paused), "it stays in hand");
}

#[test]
fn it_goes_on_while_another_room_is_open_and_ends_with_the_call() {
    let world = World::new();
    let call = world.join();
    world.shown(1, true, true, 0);
    world.until(Some(VoiceState::Playing));
    world.open(OTHER_ROOM);
    assert_eq!(world.state(), Some(VoiceState::Playing));
    let _ = block_on(world.core.leave(call));
    settle();
    assert_eq!(world.state(), None);
}

#[test]
fn a_message_without_a_video_shows_as_unreadable() {
    let world = World::new();
    let _call = world.join();
    for event_id in ["$said", "$nowhere"] {
        world.showing(event_id, 1, true, true, 0);
        let vm = world.core.watching_together().snapshot();
        let file = vm.as_ref().as_ref().map(|vm| vm.file.clone());
        assert_eq!(file, Some(SharedFile::Unreadable), "{event_id}");
    }
    assert_eq!(world.state(), None);
}

#[test]
fn only_a_video_of_the_calls_own_room_can_be_shown() {
    let world = World::new();
    let call = world.join();
    world.open(OTHER_ROOM);
    world.core.show_to_call(&call, &EventId::new(VIDEO));
    assert!(world.asked().is_empty());
    world.open(ROOM);
    world.core.show_to_call(&call, &EventId::new(VIDEO));
    world.core.watch_together(&call, false);
    assert_eq!(world.asked(), [shows(false, 0), WatchRequest::Leave]);
}

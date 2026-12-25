//! Playing videos, over a player that shows plain pictures.
#![cfg(feature = "fake")]
#![allow(clippy::arithmetic_side_effects, clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use photon_api::frames::CpuPicture;
use photon_api::frames::FrameSink;
use photon_api::frames::FrameTarget;
use photon_api::frames::GpuFrame;
use photon_api::frames::GpuImport;
use photon_api::frames::GpuRefusal;
use photon_api::media::MediaKey;
use photon_api::session::SessionApi;
use photon_api::timeline::Attachment;
use photon_api::timeline::FileToSend;
use photon_api::timeline::TimelineApi;
use photon_api::videos::VideosApi;
use photon_api::videos::target;
use photon_api::voice_messages::VoiceMessagesApi;
use photon_api::voice_messages::VoiceState;
use photon_client::ItemBody;
use photon_client::ItemContent;
use photon_client::Media;
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort;
use photon_platform::FrameSlot;
use photon_platform::video_player::VideoClip;
use photon_platform::video_player::VideoPlayer;
use photon_platform::voice_player::TellVoice;
use photon_platform::voice_player::VoiceProgress;
use photon_platform::voice_player::VoiceRun;
use photon_types::VideoFrame;
use photon_types::VideoPicture;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::lock_photon;
use support::message_from_other;
use support::room_summary;

const ROOM: &str = "!video:example.org";
const CLIP: &str = "mxc://example.org/clip";
const OTHER: &str = "mxc://example.org/other";
const BROKEN: &str = "mxc://example.org/broken";
const HUGE: &str = "mxc://example.org/huge";
const FILE: &[u8] = include_bytes!("data/small.mp4");

struct Played {
    from: Duration,
    slot: FrameSlot,
    tell: TellVoice,
    stopped: Box<dyn Fn() -> bool + Send>,
}

/// Keeps what it was asked to play, for the test to act on.
#[derive(Default)]
struct Recorder(Mutex<Vec<Played>>);

impl VideoPlayer for Recorder {
    fn play(&self, _: VideoClip, from: Duration, slot: FrameSlot, tell: TellVoice) -> VoiceRun {
        let run = VoiceRun::default();
        self.0.lock().expect("not poisoned").push(Played {
            from,
            slot,
            tell,
            stopped: Box::new(run.stopped()),
        });
        run
    }

    /// A wide grey picture, for a clip that has any.
    fn still(&self, clip: &VideoClip) -> Option<VideoFrame> {
        (!clip.pictures.is_empty()).then(|| VideoFrame {
            width: 1600,
            height: 900,
            data: vec![90; 1600 * 900 * 4],
            timestamp_us: 0,
        })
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

    /// Show a picture `width` pixels wide.
    fn picture(&self, at: usize, width: u32) {
        let data = vec![0; usize::try_from(width).expect("small") * 8];
        let picture = VideoPicture::Rgba(VideoFrame {
            width,
            height: 2,
            data,
            timestamp_us: 0,
        });
        self.with(at, |played| played.slot.put(picture));
    }

    fn stopped(&self, at: usize) -> bool {
        self.with(at, |played| (played.stopped)())
    }
}

/// The width of the picture it shows, if any.
#[derive(Default)]
struct Screen(Option<u32>);

impl FrameSink for Screen {
    type Gpu = ();

    fn show_picture(&mut self, on: &FrameTarget, picture: CpuPicture) {
        assert_eq!(*on, target());
        self.0 = Some(picture.width());
    }

    fn show_gpu_frame(&mut self, _: &FrameTarget, _: GpuFrame) -> GpuImport {
        GpuImport::Refused(GpuRefusal::NotOnThisPlatform)
    }

    fn clear(&mut self, on: &FrameTarget) {
        assert_eq!(*on, target());
        self.0 = None;
    }
}

fn video(key: &str, size: u64) -> ItemContent {
    ItemContent::Video {
        name: "clip.mp4".to_owned(),
        caption: Some("Look at this".to_owned()),
        size: Some(size),
        media: Media::plain(key),
        width: Some(64),
        height: Some(48),
        length: Some(Duration::from_secs(1)),
    }
}

fn opened() -> (FakeCore, Arc<Recorder>) {
    let client = fake_client();
    let core = fake_core(&client);
    let _ = fresh_signed_in(&core);
    let items = [(CLIP, 9), (OTHER, 9), (BROKEN, 9), (HUGE, 1 << 40)].map(|(key, size)| {
        let mut item = message_from_other(key, "");
        if let ItemBody::Event(event) = &mut item.body {
            event.content = video(key, size);
        }
        item
    });
    let _ = client
        .clone()
        .with_room(room_summary(ROOM), items.into())
        .with_room(room_summary("!else:example.org"), Vec::new());
    client.set_media(CLIP, FILE.to_vec());
    client.set_media(OTHER, FILE.to_vec());
    client.set_media(BROKEN, b"no video at all".to_vec());
    show(&core, ROOM);
    let player = Arc::new(Recorder::default());
    core.use_video_player(Arc::<Recorder>::clone(&player));
    (core, player)
}

fn show(core: &FakeCore, room: &str) {
    block_on(core.port().open_room(room.to_owned())).expect("the room opens");
    core.show_room(Some(room));
    core.pump();
}

fn play(core: &FakeCore, key: &str, from: Option<Duration>) {
    block_on(core.play_video(&MediaKey::new(key), from));
}

/// What is in hand: its state and how far it is.
fn now(core: &FakeCore) -> Option<(VoiceState, Duration)> {
    let playing = core.video_playing().snapshot();
    playing.as_ref().as_ref().map(|now| (now.state, now.at))
}

const fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

#[test]
fn a_video_is_a_row_with_its_size_and_length_and_one_too_large_is_a_file() {
    let (core, _player) = opened();
    let shown = core.timeline().snapshot();
    let row = shown.rows.first().expect("a row");
    assert_eq!(&*row.body, "clip.mp4: Look at this");
    let Some(Attachment::Video {
        caption,
        width,
        length,
        pictured,
        ..
    }) = &row.attachment
    else {
        panic!("it is no video: {:?}", row.attachment);
    };
    assert_eq!(caption.as_deref(), Some("Look at this"));
    assert_eq!((*width, *length), (Some(64), Some(ms(1000))));
    assert!(!pictured, "its sender gave no picture of it");
    let huge = shown.rows.last().expect("a row");
    assert!(matches!(&huge.attachment, Some(Attachment::File { .. })));
}

#[test]
fn it_plays_pauses_and_goes_on_from_there() {
    let (core, player) = opened();
    assert!(core.plays_videos());
    play(&core, CLIP, None);
    assert_eq!(now(&core), Some((VoiceState::Playing, ms(0))));
    player.tell(0, VoiceProgress::At(ms(300)));
    core.pause_video();
    assert!(player.stopped(0));
    assert_eq!(now(&core), Some((VoiceState::Paused, ms(300))));
    play(&core, CLIP, None);
    assert_eq!(player.with(1, |played| played.from), ms(300));
    player.tell(1, VoiceProgress::Ended);
    assert_eq!(now(&core), None);
}

#[test]
fn its_pictures_are_shown_until_it_is_over_and_never_as_another() {
    let (core, player) = opened();
    let mut screen = Screen::default();
    play(&core, CLIP, None);
    core.show_video(&mut screen);
    assert_eq!(screen.0, None);
    player.picture(0, 4);
    core.show_video(&mut screen);
    assert_eq!(screen.0, Some(4));
    core.pause_video();
    core.show_video(&mut screen);
    assert_eq!(screen.0, Some(4), "the last one stays while it is paused");

    play(&core, OTHER, None);
    player.picture(0, 4);
    core.show_video(&mut screen);
    assert_eq!(screen.0, None, "a late picture of the first is not the second");
    player.picture(1, 6);
    core.show_video(&mut screen);
    assert_eq!(screen.0, Some(6));
    player.tell(1, VoiceProgress::Ended);
    core.show_video(&mut screen);
    assert_eq!(screen.0, None);
}

#[test]
fn a_file_that_is_no_video_fails() {
    let (core, player) = opened();
    play(&core, BROKEN, None);
    assert_eq!(now(&core).map(|now| now.0), Some(VoiceState::Failed));
    assert!(player.0.lock().expect("not poisoned").is_empty());
}

#[test]
fn it_stops_when_another_room_opens() {
    let (core, player) = opened();
    play(&core, CLIP, None);
    show(&core, "!else:example.org");
    assert!(player.stopped(0));
    assert_eq!(now(&core), None);
}

#[test]
fn a_voice_message_pauses_it() {
    let (core, player) = opened();
    play(&core, CLIP, None);
    let voice = core.play_voice(&MediaKey::new("mxc://example.org/voice"), None);
    assert!(player.stopped(0));
    assert_eq!(now(&core).map(|now| now.0), Some(VoiceState::Paused));
    drop(voice);
}

/// Send `file` as `name` from an account that can play videos, and give what its room shows.
fn sent(name: &str, file: &[u8], plays: bool) -> ItemContent {
    let client = fake_client().with_room(room_summary(ROOM), Vec::new());
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    if plays {
        core.use_video_player(Arc::new(Recorder::default()));
    }
    block_on(core.port().open_room(ROOM.to_owned())).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    let file = FileToSend {
        in_reply_to: None,
        filename: name.to_owned(),
        bytes: file.to_vec(),
        caption: None,
        thread_root: None,
    };
    block_on(core.send_file(&session, file)).expect("sent");
    let items = block_on(client.open_timeline(ROOM)).expect("the room");
    match items.last().map(|item| item.body.clone()) {
        Some(ItemBody::Event(event)) => event.content,
        other => panic!("no message: {other:?}"),
    }
}

#[test]
fn a_file_does_not_go_out_as_the_next_account() {
    let client = fake_client().with_room(room_summary(ROOM), Vec::new());
    let core = fake_core(&client);
    let session = fresh_signed_in(&core);
    block_on(core.port().open_room(ROOM.to_owned())).expect("the room opens");
    core.show_room(Some(ROOM));
    core.pump();
    let file = FileToSend {
        in_reply_to: None,
        filename: "trip.mp4".to_owned(),
        bytes: FILE.to_vec(),
        caption: None,
        thread_root: None,
    };
    let sending = core.send_file(&session, file);
    drop(block_on(core.sign_out(session)));
    let _next = fresh_signed_in(&core);
    assert!(block_on(sending).is_err());
    let items = block_on(client.open_timeline(ROOM)).expect("the room");
    assert!(items.is_empty());
}

#[test]
fn a_video_is_sent_with_a_still_its_size_and_its_length() {
    for plays in [true, false] {
        let ItemContent::Video { media, width, height, length, .. } = sent("trip.mp4", FILE, plays)
        else {
            panic!("not a video");
        };
        assert_eq!(media.has_thumbnail(), plays);
        // The size it says it has, whatever the still's.
        assert_eq!((width, height), (Some(128), Some(72)));
        assert_eq!(length, Some(Duration::from_millis(1200)));
    }
    let broken = sent("trip.mp4", b"not one", true);
    let ItemContent::Video { media, length: None, .. } = broken else {
        panic!("it is sent as it is: {broken:?}");
    };
    assert!(!media.has_thumbnail());
}

#[test]
fn locking_photon_pauses_it() {
    let (core, player) = opened();
    play(&core, CLIP, None);
    player.tell(0, VoiceProgress::At(ms(400)));
    lock_photon(&core);
    assert!(player.stopped(0));
    assert_eq!(now(&core), Some((VoiceState::Paused, ms(400))));
}

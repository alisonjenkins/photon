//! Recording voice messages, with a microphone the test speaks into.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use photon_api::DraftId;
use photon_api::EventId;
use photon_api::RoomId;
use photon_api::drafts::DraftsApi as _;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_api::strings::MessageId;
use photon_api::timeline::Attachment;
use photon_api::timeline::TimelineApi as _;
use photon_api::timeline::TimelineRow;
use photon_api::voice_recording::RecordingState;
use photon_api::voice_recording::VoiceRecording;
use photon_api::voice_recording::VoiceRecordingApi as _;
use photon_client::fake::FakeClient;
use photon_client::fake::Operation;
use photon_core::FakeCore;
use photon_core::client_port::RoomsPort as _;
use photon_core::device_check::CheckDevices;
use photon_platform::BoxFuture;
use photon_platform::capture::AudioFrameSink;
use photon_platform::capture::CaptureHandle;
use photon_platform::devices::AudioDeviceError;
use photon_platform::devices::AudioDevices;
use photon_platform::devices::AudioDevicesCaps;
use photon_platform::devices::AudioPlayback;
use photon_platform::fake::FakeAudioDevices;
use photon_platform::fake::FakeCallEncoders;
use photon_platform::fake::FakeCamera;
use photon_types::AudioFrame;
use photon_types::MediaDevice;
use support::block_on;
use support::fake_client;
use support::fake_core;
use support::fresh_signed_in;
use support::lock_photon;
use support::message_from_other;
use support::room_summary;

const ROOM: &str = "!voice:example.org";
const ELSE: &str = "!else:example.org";

/// A microphone that hears what the test says.
#[derive(Default)]
struct Microphone {
    devices: FakeAudioDevices,
    sink: Mutex<Option<AudioFrameSink>>,
    open: Arc<AtomicUsize>,
}

struct Audio(Arc<Microphone>);

impl AudioDevices for Audio {
    fn capabilities(&self) -> AudioDevicesCaps {
        self.0.devices.capabilities()
    }

    fn list_inputs(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, AudioDeviceError>> {
        self.0.devices.list_inputs()
    }

    fn list_outputs(&self) -> BoxFuture<'_, Result<Vec<MediaDevice>, AudioDeviceError>> {
        self.0.devices.list_outputs()
    }

    fn start_capture(
        &self,
        _device_id: Option<String>,
        sink: AudioFrameSink,
    ) -> BoxFuture<'_, Result<CaptureHandle, AudioDeviceError>> {
        // Refuses when the test says so.
        let asked = self.0.devices.start_capture(None, Arc::new(|_| {}));
        Box::pin(async move {
            drop(asked.await?);
            *self.0.sink.lock().expect("not poisoned") = Some(sink);
            let open = Arc::clone(&self.0.open);
            open.fetch_add(1, Ordering::SeqCst);
            Ok(CaptureHandle::new(move || {
                open.fetch_sub(1, Ordering::SeqCst);
                Ok(())
            }))
        })
    }

    fn start_playback(
        &self,
        device_id: Option<String>,
    ) -> BoxFuture<'_, Result<AudioPlayback, AudioDeviceError>> {
        self.0.devices.start_playback(device_id)
    }
}

struct World {
    core: FakeCore,
    client: FakeClient,
    session: Session<SignedIn>,
    microphone: Arc<Microphone>,
}

impl World {
    fn new() -> Self {
        let client = fake_client();
        let core = fake_core(&client);
        let session = fresh_signed_in(&core);
        let asked = message_from_other("asked", "how did it go?");
        let _ = client
            .clone()
            .with_room(room_summary(ROOM), vec![asked])
            .with_room(room_summary(ELSE), Vec::new());
        assert!(!core.records_voice(), "no microphone yet");
        let microphone = Arc::new(Microphone::default());
        core.device_checks().use_devices(CheckDevices {
            audio: Arc::new(Audio(Arc::clone(&microphone))),
            camera: Arc::new(FakeCamera::default()),
            encoders: Arc::new(FakeCallEncoders::new()),
        });
        assert!(core.records_voice());
        let world = Self {
            core,
            client,
            session,
            microphone,
        };
        world.show(ROOM);
        world
    }

    fn show(&self, room: &str) {
        block_on(self.core.port().open_room(room.to_owned())).expect("the room opens");
        self.core.show_room(Some(room));
        self.core.pump();
    }

    /// The microphone hears `sample` for half a second.
    fn hears(&self, sample: f32) {
        let sink = self.microphone.sink.lock().expect("not poisoned").clone();
        sink.expect("the microphone was opened")(AudioFrame {
            sample_rate: 44_100,
            channels: 2,
            data: vec![sample; 44_100],
            timestamp_us: 0,
        });
    }

    fn open_now(&self) -> usize {
        self.microphone.open.load(Ordering::SeqCst)
    }

    fn now(&self) -> Option<VoiceRecording> {
        self.core.voice_recording().snapshot().as_ref().clone()
    }

    fn state(&self) -> Option<RecordingState> {
        self.now().map(|recording| recording.state)
    }

    /// Wait for the recording to show `length`: another thread encodes it.
    fn reaches(&self, length: Duration) -> VoiceRecording {
        let started = Instant::now();
        loop {
            let now = self.now().expect("a recording");
            if now.length >= length {
                return now;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "it is at {now:?}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn record(&self, draft: &DraftId) {
        block_on(self.core.record_voice(draft));
    }

    fn send(&self) {
        block_on(self.core.send_voice(&self.session));
        self.core.pump();
    }

    fn last_row(&self) -> TimelineRow {
        let shown = self.core.timeline().snapshot();
        shown.rows.last().expect("a row").clone()
    }
}

fn composer(room: &str) -> DraftId {
    DraftId::Composer(RoomId::new(room))
}

#[test]
fn what_is_recorded_goes_out_as_a_voice_message() {
    let world = World::new();
    world.record(&composer(ROOM));
    assert_eq!(world.state(), Some(RecordingState::Recording));
    world.hears(0.1);
    world.hears(0.5);
    let heard = world.reaches(Duration::from_millis(900));
    assert!(heard.level > 80, "half of full scale: {heard:?}");
    world.core.stop_voice();
    assert_eq!(world.state(), Some(RecordingState::Stopped));
    assert_eq!(world.open_now(), 0, "the microphone is let go of");
    world.send();
    assert_eq!(world.now(), None);
    let row = world.last_row();
    let Some(Attachment::Voice {
        length, loudness, ..
    }) = &row.attachment
    else {
        panic!("it is no voice message: {:?}", row.attachment);
    };
    assert_eq!(*length, Some(Duration::from_secs(1)));
    let shares: Vec<f32> = loudness.iter().map(|step| step.share()).collect();
    assert_eq!(shares.len(), 50, "a step for every packet of a short one");
    let (first, last) = (shares.first(), shares.last());
    assert!(first.is_some_and(|share| (0.15..0.25).contains(share)), "{first:?}");
    assert!(last.is_some_and(|share| *share > 0.99), "{last:?}");
}

#[test]
fn it_can_be_sent_without_stopping_first_and_answers_a_message() {
    let world = World::new();
    let draft = composer(ROOM);
    let asked = world.last_row().event_id.expect("an event");
    assert!(world.core.reply_to(&draft, &asked).is_some());
    world.record(&draft);
    world.hears(0.5);
    world.send();
    assert_eq!(world.open_now(), 0);
    assert!(world.last_row().quoted == Some(asked), "it answers the message");
    assert_eq!(world.core.reply(&draft), None, "the answer is given");
}

#[test]
fn another_room_stops_the_microphone_and_keeps_the_recording() {
    let world = World::new();
    world.record(&composer(ROOM));
    world.hears(0.5);
    world.show(ELSE);
    assert_eq!(world.open_now(), 0);
    let kept = world.now().expect("it is kept");
    assert_eq!((kept.state, kept.draft), (RecordingState::Stopped, composer(ROOM)));
    world.show(ROOM);
    world.send();
    assert!(matches!(
        world.last_row().attachment,
        Some(Attachment::Voice { .. })
    ));
}

#[test]
fn one_for_a_thread_goes_to_the_thread() {
    let world = World::new();
    let root = world.last_row().event_id.expect("an event");
    world.record(&DraftId::Thread {
        room: RoomId::new(ROOM),
        root: EventId::new(root.as_str()),
    });
    world.hears(0.5);
    world.send();
    assert_eq!(world.now(), None);
    block_on(world.core.open_thread(&world.session, &root)).expect("the thread opens");
    world.core.pump();
    let thread = world.core.thread().snapshot();
    let last = thread.rows.last().expect("a row");
    assert!(matches!(last.attachment, Some(Attachment::Voice { .. })));
}

#[test]
fn a_discarded_one_is_gone_and_a_new_one_starts_at_nothing() {
    let world = World::new();
    world.record(&composer(ROOM));
    world.hears(0.5);
    world.reaches(Duration::from_millis(400));
    world.core.discard_voice();
    assert_eq!((world.now(), world.open_now()), (None, 0));
    world.send();
    assert!(world.last_row().attachment.is_none(), "nothing to send");
    world.record(&composer(ROOM));
    let now = world.now().expect("a recording");
    assert_eq!((now.length, world.open_now()), (Duration::ZERO, 1));
    world.record(&composer(ELSE));
    assert_eq!(world.open_now(), 1, "one microphone at a time");
}

#[test]
fn a_microphone_that_does_not_open_says_why() {
    let world = World::new();
    world.microphone.devices.capture.set(AudioDeviceError::PermissionDenied);
    world.record(&composer(ROOM));
    let refused = RecordingState::Failed(MessageId::MicrophoneNotAllowed);
    assert_eq!(world.state(), Some(refused));
    world.send();
    assert_eq!(world.state(), Some(refused), "there is nothing to send");
}

#[test]
fn one_that_does_not_go_out_can_be_sent_again() {
    let world = World::new();
    world.record(&composer(ROOM));
    world.hears(0.5);
    world.client.fail_next(Operation::SendFile, "no connection");
    world.send();
    assert_eq!(world.state(), Some(RecordingState::NotSent));
    world.send();
    assert_eq!(world.now(), None);
    assert!(world.last_row().attachment.is_some());
}

#[test]
fn signing_out_lets_go_of_it() {
    let world = World::new();
    world.record(&composer(ROOM));
    world.hears(0.5);
    let microphone = Arc::clone(&world.microphone);
    let seen = world.core.voice_recording();
    drop(block_on(photon_api::session::SessionApi::sign_out(
        &world.core,
        world.session,
    )));
    assert_eq!(*seen.snapshot(), None);
    assert_eq!(microphone.open.load(Ordering::SeqCst), 0);
}

#[test]
fn locking_photon_stops_the_microphone_and_keeps_the_recording() {
    let world = World::new();
    world.record(&composer(ROOM));
    world.hears(0.5);
    lock_photon(&world.core);
    assert_eq!(world.open_now(), 0);
    assert_eq!(world.state(), Some(RecordingState::Stopped));
}

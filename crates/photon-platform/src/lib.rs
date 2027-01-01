//! Platform back-end traits for Photon.
//!
//! Every platform-specific capability is a trait here; each platform supplies
//! implementations and the rest of the app depends only on the traits. This crate must not
//! depend on anything platform-specific. See `specs/009-standalone-3d-rewrite/contracts/platform-traits.md`.

// Item names repeat their module (`screen::ScreenCaptureBackend`) because they are re-exported
// flat and read better there.
#![allow(clippy::module_name_repetitions)]

pub mod awake;
pub mod call_encode;
pub mod call_hold;
pub mod call_media;
pub mod camera_effect;
pub mod captions;
pub mod capture;
pub mod codec;
pub mod decoder_stats;
pub mod devices;
pub mod dictionaries;
pub mod direct_link;
pub mod do_not_disturb;
pub mod encoded_share;
#[cfg(feature = "fake")]
pub mod fake;
pub mod games;
pub mod idle;
pub mod local_actor;
pub mod loudness;
pub mod matrix_links;
pub mod maybe_send;
pub mod music;
pub mod network;
pub mod other_apps;
pub mod overlay;
pub mod recording;
pub mod screen;
pub mod screen_input;
pub mod screen_reader;
pub mod secret;
pub mod share_audio;
pub mod sound;
pub mod source_chooser;
pub mod speakers;
pub mod speech;
pub mod start_at_login;
pub mod traced;
pub mod translator;
pub mod tray;
pub mod ui_wake;
pub mod upstream;
pub mod voice;
pub mod video_player;
pub mod video_reader;
pub mod voice_player;
pub mod voice_places;
pub mod voice_writer;
pub mod window_owner;
pub mod xr;

/// The source carried by an error variant. `Send + Sync` so errors cross threads natively.
pub type BoxError = Box<dyn std::error::Error + Send + Sync>;

pub use call_encode::{
    AudioTuning, CallAudioEncoder, CallEncoders, CallPacket, CallVideoConfig, CallVideoEncoder,
};
pub use call_media::{
    CallMediaBackend, CallMediaCaps, ConnectError, FrameCounts, FrameSlot, KeyframeRequests,
    MediaSession, MediaWriter, PublishSpec, SessionError, SfuGrant, SlotFrame, TransportStats,
    WriteError,
};
pub use capture::{AudioFrameSink, CaptureEnd, CaptureHandle, CaptureStopError, VideoFrameSink};
pub use codec::{
    CodecCaps, CodecImpl, DecoderError, EncoderError, VideoDecoderFactory, VideoEncoderFactory,
};
pub use decoder_stats::DecodedMedia;
pub use decoder_stats::DecoderLayers;
pub use decoder_stats::DecoderStats;
pub use devices::{
    AudioDeviceError, AudioDevices, AudioDevicesCaps, AudioPlayback, CameraBackend, CameraCaps,
    CameraError,
};
pub use idle::{IdleGuard, IdleSink, IdleWatch, IdleWatchError};
pub use maybe_send::{BoxAny, BoxFnOnce, BoxFuture, MaybeSend, MaybeSync, Sink};
pub use network::{NetworkChangeSink, NetworkWatch, NetworkWatchError};
pub use screen::{
    CaptureStartError, NoScreenCapture, PickError, PickRequest, ScreenCaptureBackend,
    ScreenCaptureCaps, ShareSource,
};
pub use screen_input::HeldInput;
pub use screen_input::ScreenInput;
pub use secret::{
    SecretDeleteError, SecretGetError, SecretSetError, SecretStore, SecretStoreCaps,
    SecretStoreKind, SecretValue,
};
pub use share_audio::{
    AudioScope, NoShareAudio, ShareAudioBackend, ShareAudioCaps, ShareAudioError, StreamActivity,
};
pub use sound::{SoundClip, SoundError, SoundOutput};
pub use source_chooser::{Choice, SourceChooser, SourcePrompt};
pub use speakers::{SpeakerOutput, SpeakersFound};
pub use traced::Traced;
pub use upstream::{NoUpstreamProbe, ProbeError, UpstreamFound, UpstreamProbe, UpstreamProcessor};
pub use voice::{
    EchoCanceller, GainControl, HighPass, NoVoiceBackends, NoiseStrength, NoiseSuppressor,
    StageError, StageKind, VoiceBackends, VoiceProbability,
};
pub use window_owner::{NoWindowOwner, WindowOwner, WindowOwnerResolver};
pub use xr::{XrCaps, XrError, XrEvent, XrEventSink, XrRuntime};

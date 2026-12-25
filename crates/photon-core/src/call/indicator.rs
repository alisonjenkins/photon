//! What the user is told while a share is active (FR-020).
//!
//! A pure model built from the chosen `ShareSource` and the audio scope the audio backend
//! reports for it. The scope comes from `ShareAudioBackend::scope_for`, which is answered
//! without capturing anything, so the user can be told before any share audio is published.

use photon_platform::{AudioScope, ShareSource};
use photon_text::tr;

/// The video half: which monitor or window is on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoIndicator {
    Monitor {
        name: String,
    },
    Window {
        title: String,
    },
    /// A second camera of the user's.
    Camera {
        name: String,
    },
    /// A stream another app sends already encoded, such as OBS over WHIP.
    Stream {
        name: String,
    },
    /// No picture: the share is its audio alone.
    SoundOnly,
}

/// The audio half: what the share will carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioIndicator {
    /// Only this application's audio.
    Application {
        name: String,
        /// The backend's key for the one stream captured, carried to [`AudioScope`].
        stream: Option<String>,
    },
    /// Everything the desktop plays.
    SystemMix,
    /// The audio the streaming app sends with its picture, such as OBS's mix.
    Stream { name: String },
    /// No audio goes with the share.
    None,
}

impl AudioIndicator {
    fn for_scope(scope: AudioScope) -> Self {
        match scope {
            AudioScope::Application { name, stream } => Self::Application { name, stream },
            AudioScope::SystemMix => Self::SystemMix,
            AudioScope::NoAudio => Self::None,
        }
    }

    /// The capture scope this audio was started with; `None` for a stream's own audio and
    /// for no audio, which no capture scope describes.
    #[must_use]
    pub fn scope(&self) -> Option<AudioScope> {
        match self {
            Self::Application { name, stream } => Some(AudioScope::Application {
                name: name.clone(),
                stream: stream.clone(),
            }),
            Self::SystemMix => Some(AudioScope::SystemMix),
            Self::Stream { .. } | Self::None => None,
        }
    }
}

/// What the user is told while a share is active.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareIndicator {
    pub video: VideoIndicator,
    pub audio: AudioIndicator,
}

impl ShareIndicator {
    #[must_use]
    pub fn for_share(source: ShareSource, scope: AudioScope) -> Self {
        let video = match source {
            ShareSource::Monitor { name, .. } => VideoIndicator::Monitor { name },
            ShareSource::Window { title, .. } => VideoIndicator::Window { title },
        };
        Self {
            video,
            audio: AudioIndicator::for_scope(scope),
        }
    }

    /// A stream from `name` (OBS), carrying its own audio.
    #[must_use]
    pub fn for_stream(name: &str) -> Self {
        Self {
            video: VideoIndicator::Stream {
                name: name.to_owned(),
            },
            audio: AudioIndicator::Stream {
                name: name.to_owned(),
            },
        }
    }

    /// The camera called `name`, which brings no audio: the microphone carries the voice.
    #[must_use]
    pub fn for_camera(name: &str) -> Self {
        Self {
            video: VideoIndicator::Camera {
                name: name.to_owned(),
            },
            audio: AudioIndicator::None,
        }
    }

    /// Sound with no picture, carrying `scope`.
    #[must_use]
    pub fn for_sound(scope: AudioScope) -> Self {
        Self {
            video: VideoIndicator::SoundOnly,
            audio: AudioIndicator::for_scope(scope),
        }
    }

    /// The same share, now carrying `scope`.
    #[must_use]
    pub fn with_audio(self, scope: AudioScope) -> Self {
        Self {
            audio: AudioIndicator::for_scope(scope),
            ..self
        }
    }

    /// The same share once its audio is known not to be published.
    #[must_use]
    pub fn without_audio(self) -> Self {
        Self {
            audio: AudioIndicator::None,
            ..self
        }
    }

    /// The one line the overlay shows.
    #[must_use]
    pub fn text(&self) -> String {
        let video = match &self.video {
            VideoIndicator::Monitor { name } => tr!("Sharing monitor \"{name}\"", name = name),
            VideoIndicator::Window { title } => tr!("Sharing window \"{title}\"", title = title),
            VideoIndicator::Camera { name } => tr!("Sharing camera \"{name}\"", name = name),
            VideoIndicator::Stream { name } => tr!("Sharing the stream from {name}", name = name),
            VideoIndicator::SoundOnly => tr!("Sharing sound only").to_owned(),
        };
        let audio = match &self.audio {
            AudioIndicator::Application { name, .. } => tr!("audio: only {name}", name = name),
            AudioIndicator::SystemMix => tr!("audio: all system sound").to_owned(),
            AudioIndicator::Stream { name } => tr!("audio: {name}'s mix", name = name),
            AudioIndicator::None => tr!("no audio").to_owned(),
        };
        format!("{video}, {audio}")
    }
}

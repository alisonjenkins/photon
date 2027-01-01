//! How much data the user's own camera and screen share are sent with (parity C9).
//!
//! The Calls page sets a [`VideoQuality`] for each on a [`VideoQualityControl`], which every
//! call's encode workers follow: a change in the middle of a call starts a new encoder at the
//! next picture, so nobody has to rejoin or share again.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use photon_platform::call_media::PublishSpec;
use photon_platform::call_media::TrackKind;
use photon_platform::codec::VideoCodec;
use serde::{Deserialize, Serialize};

/// How a picture is weighed against the upload it takes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoQuality {
    /// A smaller picture at a fraction of the data.
    SaveData,
    #[default]
    Standard,
    /// The standard size, at twice the data.
    Sharper,
    /// For a shared screen: a larger picture, less often, so small text stays readable.
    Text,
    /// For a shared screen: twice the pictures a second at a smaller size, for games.
    Smooth,
}

/// The largest size, the bitrate and the rate one track is sent at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendLimits {
    pub max_size: (u32, u32),
    pub bitrate_kbps: u32,
    /// Pictures a second. Under [`FRAMERATE`], pictures that come sooner are left out.
    pub framerate: u32,
}

/// The rate of the captures, but for a share that began as [`VideoQuality::Smooth`]: what is
/// sent when nothing is left out.
pub const FRAMERATE: u32 = 30;

/// The largest size a shared screen is sent at, unless the user picked [`VideoQuality::Text`].
const SCREEN_MAX_SIZE: (u32, u32) = (1920, 1080);

/// How the camera is sent in low bandwidth mode: enough to see a face, on a poor upload.
const LOW_BANDWIDTH_CAMERA: SendLimits = SendLimits {
    max_size: (320, 180),
    bitrate_kbps: 150,
    framerate: FRAMERATE,
};

impl VideoQuality {
    /// The camera's choices, in the order the settings list them.
    pub const CAMERA: [Self; 3] = [Self::SaveData, Self::Standard, Self::Sharper];

    /// A shared screen's choices, in the order the settings list them.
    pub const SCREEN: [Self; 5] = [
        Self::SaveData,
        Self::Standard,
        Self::Sharper,
        Self::Text,
        Self::Smooth,
    ];

    /// How the camera is sent. The camera itself is asked for 720p, so no choice is larger.
    #[must_use]
    pub const fn camera(self) -> SendLimits {
        let (max_size, bitrate_kbps) = match self {
            Self::SaveData => ((640, 360), 500),
            Self::Standard | Self::Text | Self::Smooth => ((1280, 720), 1_500),
            Self::Sharper => ((1280, 720), 3_000),
        };
        SendLimits {
            max_size,
            bitrate_kbps,
            framerate: FRAMERATE,
        }
    }

    /// How a shared screen is sent.
    #[must_use]
    pub const fn screen(self) -> SendLimits {
        let (max_size, bitrate_kbps, framerate) = match self {
            Self::SaveData => ((1280, 720), 1_000, FRAMERATE),
            Self::Standard => (SCREEN_MAX_SIZE, 2_500, FRAMERATE),
            Self::Sharper => (SCREEN_MAX_SIZE, 5_000, FRAMERATE),
            // Fewer pixels a second than the standard, for the same data.
            Self::Text => ((2560, 1440), 2_500, 10),
            // Fewer pixels a second than the standard too, so it is no more to encode.
            Self::Smooth => ((1280, 720), 4_000, 60),
        };
        SendLimits {
            max_size,
            bitrate_kbps,
            framerate,
        }
    }

    const fn code(self) -> u8 {
        match self {
            Self::Standard => 0,
            Self::SaveData => 1,
            Self::Sharper => 2,
            Self::Text => 3,
            Self::Smooth => 4,
        }
    }

    const fn from_code(code: u8) -> Self {
        match code {
            1 => Self::SaveData,
            2 => Self::Sharper,
            3 => Self::Text,
            4 => Self::Smooth,
            _ => Self::Standard,
        }
    }
}

/// The qualities every call's camera and share follow, and whether the call is to use as
/// little data as it can (parity C8). Read for each picture, so it is numbers and no lock.
#[derive(Debug, Default)]
pub struct VideoQualityControl {
    /// The codec picked, as [`Self::set_codec`] numbers it.
    codec: AtomicU8,
    camera: AtomicU8,
    screen: AtomicU8,
    low_bandwidth: AtomicBool,
    /// Other people's cameras stay as they are shown, also on a connection that cannot take them.
    keeps_cameras: AtomicBool,
    /// Pictures a second the running share is captured at; 0 before the first.
    share_rate: AtomicU32,
}

impl VideoQualityControl {
    /// Send the pictures in `codec` from the next publish on; `None` leaves it to the call.
    pub fn set_codec(&self, codec: Option<VideoCodec>) {
        let number = match codec {
            Some(VideoCodec::Vp8) => 1,
            Some(VideoCodec::H264) => 2,
            // Nothing here encodes the others.
            Some(VideoCodec::Vp9 | VideoCodec::Av1) | None => 0,
        };
        self.codec.store(number, Ordering::Relaxed);
    }

    /// How `track` is to be published, given what was picked.
    #[must_use]
    pub fn publish_spec(&self, track: TrackKind) -> PublishSpec {
        let video = matches!(track, TrackKind::Camera | TrackKind::Screen);
        let codec = match self.codec.load(Ordering::Relaxed) {
            1 if video => Some(VideoCodec::Vp8),
            2 if video => Some(VideoCodec::H264),
            _ => None,
        };
        PublishSpec { codec, size: None }
    }

    /// Send the camera at `camera` and a shared screen at `screen` from the next picture.
    pub fn set(&self, camera: VideoQuality, screen: VideoQuality) {
        self.camera.store(camera.code(), Ordering::Relaxed);
        self.screen.store(screen.code(), Ordering::Relaxed);
    }

    /// Turn low bandwidth mode on or off: while on, the picked qualities wait.
    pub fn set_low_bandwidth(&self, on: bool) {
        self.low_bandwidth.store(on, Ordering::Relaxed);
    }

    /// Whether other people's cameras are held back and the own pictures are sent small.
    #[must_use]
    pub fn low_bandwidth(&self) -> bool {
        self.low_bandwidth.load(Ordering::Relaxed)
    }

    /// Whether other people's cameras may get smaller, and stop, while the connection cannot
    /// take them.
    pub fn set_adapts_cameras(&self, adapts: bool) {
        self.keeps_cameras.store(!adapts, Ordering::Relaxed);
    }

    /// As last set; they may until then.
    #[must_use]
    pub fn adapts_cameras(&self) -> bool {
        !self.keeps_cameras.load(Ordering::Relaxed)
    }

    /// A share starts to be captured now. Returns how many pictures a second it is to give, at
    /// most: a capture keeps the rate it began with, whatever is picked later.
    pub fn share_starts(&self) -> u32 {
        let rate = self.limits(TrackKind::Screen).framerate.max(FRAMERATE);
        self.share_rate.store(rate, Ordering::Relaxed);
        rate
    }

    /// Pictures a second that come from the capture of `track`, at most.
    #[must_use]
    pub fn captured_rate(&self, track: TrackKind) -> u32 {
        if matches!(track, TrackKind::Screen) {
            self.share_rate.load(Ordering::Relaxed).max(FRAMERATE)
        } else {
            FRAMERATE
        }
    }

    /// How `track` is sent now; a track with no picture answers as the camera does.
    #[must_use]
    pub fn limits(&self, track: TrackKind) -> SendLimits {
        let screen = matches!(track, TrackKind::Screen);
        if self.low_bandwidth() {
            return if screen {
                VideoQuality::SaveData.screen()
            } else {
                LOW_BANDWIDTH_CAMERA
            };
        }
        if screen {
            VideoQuality::from_code(self.screen.load(Ordering::Relaxed)).screen()
        } else {
            VideoQuality::from_code(self.camera.load(Ordering::Relaxed)).camera()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_track_follows_its_own_choice() {
        let control = VideoQualityControl::default();
        assert_eq!(
            control.limits(TrackKind::Camera),
            VideoQuality::Standard.camera()
        );
        assert_eq!(
            control.limits(TrackKind::Screen),
            VideoQuality::Standard.screen()
        );
        for camera in VideoQuality::CAMERA {
            for screen in VideoQuality::SCREEN {
                control.set(camera, screen);
                assert_eq!(control.limits(TrackKind::Camera), camera.camera());
                assert_eq!(control.limits(TrackKind::Screen), screen.screen());
            }
        }
    }

    #[test]
    fn a_picked_codec_is_for_pictures_only() {
        let control = VideoQualityControl::default();
        let codec = |track| control.publish_spec(track).codec;
        assert_eq!(codec(TrackKind::Camera), None);
        for picked in [VideoCodec::Vp8, VideoCodec::H264] {
            control.set_codec(Some(picked));
            assert_eq!(codec(TrackKind::Camera), Some(picked));
            assert_eq!(codec(TrackKind::Screen), Some(picked));
            assert_eq!(codec(TrackKind::Microphone), None);
        }
        control.set_codec(None);
        assert_eq!(codec(TrackKind::Screen), None);
    }

    #[test]
    fn low_bandwidth_is_below_every_choice_and_gives_the_choice_back() {
        let control = VideoQualityControl::default();
        control.set(VideoQuality::Sharper, VideoQuality::Sharper);
        control.set_low_bandwidth(true);
        let camera = control.limits(TrackKind::Camera).bitrate_kbps;
        assert!(camera < VideoQuality::SaveData.camera().bitrate_kbps);
        assert_eq!(control.limits(TrackKind::Screen), VideoQuality::SaveData.screen());
        control.set_low_bandwidth(false);
        assert_eq!(control.limits(TrackKind::Camera), VideoQuality::Sharper.camera());
    }

    #[test]
    fn each_step_up_takes_more_data() {
        for limits in [VideoQuality::camera, VideoQuality::screen] {
            let rates = VideoQuality::CAMERA.map(|quality| limits(quality).bitrate_kbps);
            assert!(rates.is_sorted_by(|a, b| a < b), "{rates:?}");
        }
    }

    /// Text gets more of each picture, and costs neither more data nor more encoding.
    #[test]
    fn text_is_a_larger_picture_for_the_data_and_the_work_of_the_standard() {
        let (text, standard) = (VideoQuality::Text.screen(), VideoQuality::Standard.screen());
        let pixels = |limits: SendLimits| limits.max_size.0 * limits.max_size.1;
        assert!(pixels(text) > pixels(standard));
        assert!(pixels(text) * text.framerate < pixels(standard) * standard.framerate);
        assert_eq!(text.bitrate_kbps, standard.bitrate_kbps);
    }

    #[test]
    fn smooth_is_twice_the_pictures_for_less_work_than_the_standard() {
        let (smooth, standard) = (VideoQuality::Smooth.screen(), VideoQuality::Standard.screen());
        assert_eq!(smooth.framerate, 2 * standard.framerate);
        let work = |limits: SendLimits| limits.max_size.0 * limits.max_size.1 * limits.framerate;
        assert!(work(smooth) < work(standard));
    }

    #[test]
    fn a_share_is_captured_at_the_rate_it_began_with() {
        let control = VideoQualityControl::default();
        assert_eq!(control.captured_rate(TrackKind::Screen), FRAMERATE);
        control.set(VideoQuality::Standard, VideoQuality::Smooth);
        assert_eq!(control.captured_rate(TrackKind::Screen), FRAMERATE, "not yet");
        assert_eq!(control.share_starts(), 60);
        control.set(VideoQuality::Standard, VideoQuality::Text);
        assert_eq!(control.captured_rate(TrackKind::Screen), 60, "it goes on");
        assert_eq!(control.captured_rate(TrackKind::Camera), FRAMERATE);
        assert_eq!(control.share_starts(), FRAMERATE, "text is thinned out later");
    }
}

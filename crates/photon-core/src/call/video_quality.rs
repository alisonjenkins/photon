//! How much data the user's own camera and screen share are sent with (parity C9).
//!
//! The Calls page sets a [`VideoQuality`] for each on a [`VideoQualityControl`], which every
//! call's encode workers follow: a change in the middle of a call starts a new encoder at the
//! next picture, so nobody has to rejoin or share again.

use std::sync::atomic::{AtomicU8, Ordering};

use photon_platform::call_media::TrackKind;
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
}

/// The largest size, the bitrate and the rate one track is sent at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendLimits {
    pub max_size: (u32, u32),
    pub bitrate_kbps: u32,
    /// Pictures a second. Under [`FRAMERATE`], pictures that come sooner are left out.
    pub framerate: u32,
}

/// The rate of the captures: what is sent when nothing is left out.
pub const FRAMERATE: u32 = 30;

/// The largest size a shared screen is sent at, unless the user picked [`VideoQuality::Text`].
const SCREEN_MAX_SIZE: (u32, u32) = (1920, 1080);

impl VideoQuality {
    /// The camera's choices, in the order the settings list them.
    pub const CAMERA: [Self; 3] = [Self::SaveData, Self::Standard, Self::Sharper];

    /// A shared screen's choices, in the order the settings list them.
    pub const SCREEN: [Self; 4] = [Self::SaveData, Self::Standard, Self::Sharper, Self::Text];

    /// How the camera is sent. The camera itself is asked for 720p, so no choice is larger.
    #[must_use]
    pub const fn camera(self) -> SendLimits {
        let (max_size, bitrate_kbps) = match self {
            Self::SaveData => ((640, 360), 500),
            Self::Standard | Self::Text => ((1280, 720), 1_500),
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
        }
    }

    const fn from_code(code: u8) -> Self {
        match code {
            1 => Self::SaveData,
            2 => Self::Sharper,
            3 => Self::Text,
            _ => Self::Standard,
        }
    }
}

/// The qualities every call's camera and share follow. Read for each picture, so it is two
/// numbers and no lock.
#[derive(Debug, Default)]
pub struct VideoQualityControl {
    camera: AtomicU8,
    screen: AtomicU8,
}

impl VideoQualityControl {
    /// Send the camera at `camera` and a shared screen at `screen` from the next picture.
    pub fn set(&self, camera: VideoQuality, screen: VideoQuality) {
        self.camera.store(camera.code(), Ordering::Relaxed);
        self.screen.store(screen.code(), Ordering::Relaxed);
    }

    /// How `track` is sent now; a track with no picture answers as the camera does.
    #[must_use]
    pub fn limits(&self, track: TrackKind) -> SendLimits {
        if matches!(track, TrackKind::Screen) {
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
}

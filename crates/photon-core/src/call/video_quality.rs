//! How much data the user's own camera and screen share are sent with (parity C9).
//!
//! The Calls page sets a [`VideoQuality`] for each on a [`VideoQualityControl`], which every
//! call's encode workers follow: a change in the middle of a call starts a new encoder at the
//! next picture, so nobody has to rejoin or share again.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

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
}

/// The largest size and the bitrate one track is sent at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendLimits {
    pub max_size: (u32, u32),
    pub bitrate_kbps: u32,
}

/// The largest size a shared screen is sent at. The capture is told this too, so a monitor
/// far larger is shrunk as it is read rather than converted whole and scaled for sending.
pub const SCREEN_MAX_SIZE: (u32, u32) = (1920, 1080);

/// How the camera is sent in low bandwidth mode: enough to see a face, on a poor upload.
const LOW_BANDWIDTH_CAMERA: SendLimits = SendLimits {
    max_size: (320, 180),
    bitrate_kbps: 150,
};

impl VideoQuality {
    /// Every quality, in the order the settings list them.
    pub const ALL: [Self; 3] = [Self::SaveData, Self::Standard, Self::Sharper];

    /// How the camera is sent. The camera itself is asked for 720p, so no choice is larger.
    #[must_use]
    pub const fn camera(self) -> SendLimits {
        let (max_size, bitrate_kbps) = match self {
            Self::SaveData => ((640, 360), 500),
            Self::Standard => ((1280, 720), 1_500),
            Self::Sharper => ((1280, 720), 3_000),
        };
        SendLimits {
            max_size,
            bitrate_kbps,
        }
    }

    /// How a shared screen is sent.
    #[must_use]
    pub const fn screen(self) -> SendLimits {
        let (max_size, bitrate_kbps) = match self {
            Self::SaveData => ((1280, 720), 1_000),
            Self::Standard => (SCREEN_MAX_SIZE, 2_500),
            Self::Sharper => (SCREEN_MAX_SIZE, 5_000),
        };
        SendLimits {
            max_size,
            bitrate_kbps,
        }
    }

    const fn code(self) -> u8 {
        match self {
            Self::Standard => 0,
            Self::SaveData => 1,
            Self::Sharper => 2,
        }
    }

    const fn from_code(code: u8) -> Self {
        match code {
            1 => Self::SaveData,
            2 => Self::Sharper,
            _ => Self::Standard,
        }
    }
}

/// The qualities every call's camera and share follow, and whether the call is to use as
/// little data as it can (parity C8). Read for each picture, so it is numbers and no lock.
#[derive(Debug, Default)]
pub struct VideoQualityControl {
    camera: AtomicU8,
    screen: AtomicU8,
    low_bandwidth: AtomicBool,
}

impl VideoQualityControl {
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
        for camera in VideoQuality::ALL {
            for screen in VideoQuality::ALL {
                control.set(camera, screen);
                assert_eq!(control.limits(TrackKind::Camera), camera.camera());
                assert_eq!(control.limits(TrackKind::Screen), screen.screen());
            }
        }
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
            let rates = VideoQuality::ALL.map(|quality| limits(quality).bitrate_kbps);
            assert!(rates.is_sorted_by(|a, b| a < b), "{rates:?}");
        }
    }
}

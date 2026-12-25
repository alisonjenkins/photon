//! The Calls page's row for the format the camera and a shared screen are sent in (parity C9).

use photon_api::settings::Row;
use photon_api::settings::SettingsEditError;
use photon_platform::codec::VideoCodec;
use serde::{Deserialize, Serialize};

use super::calls::unknown_row;
use crate::settings::{Applied, Setting, SettingsError, SettingsService};

pub(super) const VIDEO_FORMAT: &str = "video-format";

/// The format the user picked.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum VideoFormat {
    /// H.264 where the graphics card makes it, else VP8.
    #[default]
    Automatic,
    Vp8,
    H264,
}

impl VideoFormat {
    /// Each of them, in the order they are offered.
    const ALL: [Self; 3] = [Self::Automatic, Self::Vp8, Self::H264];

    const fn codec(self) -> Option<VideoCodec> {
        match self {
            Self::Automatic => None,
            Self::Vp8 => Some(VideoCodec::Vp8),
            Self::H264 => Some(VideoCodec::H264),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct KeptVideoFormat {
    format: VideoFormat,
}

impl Setting for KeptVideoFormat {
    const KEY: &'static str = "video_format";
}

/// The row, and the codec that `settings` say to send; `None` to leave it to the call.
pub(super) fn shown(settings: &SettingsService) -> (Row, Option<VideoCodec>) {
    let kept = settings
        .value::<KeptVideoFormat>()
        .unwrap_or_default()
        .format;
    let picked = VideoFormat::ALL.iter().position(|format| *format == kept);
    let row = Row::choice(
        VIDEO_FORMAT,
        "Video format",
        ["Automatic", "VP8", "H.264"],
        picked.unwrap_or_default(),
    )
    .hint(
        "Automatic uses H.264 when your graphics card can make it, and VP8 otherwise. Pick VP8 if \
         others see a broken picture from you. It counts from the next time you turn your camera \
         on or share.",
    );
    (row, kept.codec())
}

/// Keep the format at `index` in `settings`.
///
/// # Errors
///
/// When there is none at that place.
pub(super) fn pick(
    settings: &SettingsService,
    index: usize,
) -> Result<Result<Applied, SettingsError>, SettingsEditError> {
    let format = VideoFormat::ALL.get(index).copied();
    let format = format.ok_or_else(|| unknown_row(VIDEO_FORMAT))?;
    Ok(settings.set(&KeptVideoFormat { format }))
}

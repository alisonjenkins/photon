//! The calls page's row for how much of the own share is kept for a clip (spec 021 B83).

use std::time::Duration;

use photon_api::settings::{Row, SettingsEditError};
use serde::{Deserialize, Serialize};

use super::calls::unknown_row;
use crate::settings::{Applied, Setting, SettingsError, SettingsService};
use crate::share_clip::Clips;

pub(super) const CLIP_LENGTH: &str = "clip-length";

/// The lengths to pick from, in seconds.
const LENGTHS: [u16; 5] = [0, 15, 30, 60, 120];

/// How much is kept, in seconds; nothing at 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct KeptClipLength {
    seconds: u16,
}

impl Default for KeptClipLength {
    fn default() -> Self {
        Self { seconds: 30 }
    }
}

impl Setting for KeptClipLength {
    const KEY: &'static str = "clip_length";
}

/// Have `clips` keep as much as `settings` say, and show the row for it where clips are offered.
pub(super) fn show(clips: &Clips, settings: &SettingsService, rows: &mut Vec<Row>) {
    let kept = settings.value::<KeptClipLength>().unwrap_or_default().seconds;
    clips.set_keep(Duration::from_secs(u64::from(kept)));
    if !clips.is_offered() {
        return;
    }
    let row = Row::choice(
        CLIP_LENGTH,
        "Clips of your screen share",
        ["Off", "The last 15 seconds", "The last 30 seconds", "The last minute", "The last 2 minutes"],
        LENGTHS.iter().position(|length| *length == kept).unwrap_or_default(),
    )
    .hint(
        "While you share, this much stays in memory so that Save clip can write it to Downloads. \
         It holds your picture and its sound, and nobody's voice.",
    );
    rows.push(row);
}

/// Keep the length at `index` in `settings`.
///
/// # Errors
///
/// When there is none at that place.
pub(super) fn pick(
    settings: &SettingsService,
    index: usize,
) -> Result<Result<Applied, SettingsError>, SettingsEditError> {
    let seconds = LENGTHS.get(index).copied();
    let seconds = seconds.ok_or_else(|| unknown_row(CLIP_LENGTH))?;
    Ok(settings.set(&KeptClipLength { seconds }))
}

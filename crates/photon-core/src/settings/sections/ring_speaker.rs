//! The calls page's row for the speaker that rings for incoming calls, and what it keeps.

use std::sync::PoisonError;

use photon_api::calls::CallDevice;
use photon_api::settings::Row;
use serde::{Deserialize, Serialize};

use super::calls::{CallsPage, SPEAKER};
use crate::settings::{Setting, SettingsError};
use crate::speakers::SpeakerChoice;

/// The row that picks the speaker; [`crate::speakers::Speakers`] applies it.
pub const RING_SPEAKER: &str = "ring-speaker";
/// The action of the row's "Play" button, which rings once.
pub const RING_ACTION: &str = "ring";

/// The speaker picked for ringing; empty for the one everything plays through. Its name is
/// kept so that it can be shown while the speaker is unplugged.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct KeptRingSpeaker {
    id: String,
    label: String,
}

impl Setting for KeptRingSpeaker {
    const KEY: &'static str = "ring_speaker";
}

fn row(speakers: &SpeakerChoice) -> Row {
    let options = std::iter::once("Same as above")
        .chain(speakers.listed.iter().map(|speaker| &*speaker.label));
    Row::choice(
        RING_SPEAKER,
        "Speaker for ringing",
        options,
        speakers.selected(),
    )
    .hint("Incoming calls ring here, so you hear them with your headset off.")
    .action(RING_ACTION, "Play")
}

impl CallsPage {
    /// Put the row under the speaker's, where there is one.
    pub(super) fn add_ring_row(&self, rows: &mut Vec<Row>) {
        let at = rows.iter().position(|row| row.id == SPEAKER);
        if let Some(under) = at.and_then(|at| at.checked_add(1)) {
            rows.insert(under, row(&self.ring_speakers()));
        }
    }

    /// What the row shows.
    pub(crate) fn ring_speakers(&self) -> SpeakerChoice {
        let speakers = self.ring_speakers.lock().unwrap_or_else(PoisonError::into_inner);
        speakers.clone()
    }

    /// The speaker picked for ringing in this run or an earlier one.
    pub(crate) fn kept_ring_speaker(&self) -> Option<CallDevice> {
        let kept = self.kept_in().value::<KeptRingSpeaker>()?;
        (!kept.id.is_empty()).then(|| CallDevice {
            id: kept.id.into(),
            label: kept.label.into(),
        })
    }

    /// Keep `speaker` as the one picked for ringing.
    ///
    /// # Errors
    /// [`SettingsError`] when its file could not be written; the choice holds for this run.
    pub(crate) fn keep_ring_speaker(
        &self,
        speaker: Option<&CallDevice>,
    ) -> Result<(), SettingsError> {
        let kept = speaker.map_or_else(KeptRingSpeaker::default, |speaker| KeptRingSpeaker {
            id: speaker.id.to_string(),
            label: speaker.label.to_string(),
        });
        self.kept_in().set(&kept).map(|_| ())
    }
}

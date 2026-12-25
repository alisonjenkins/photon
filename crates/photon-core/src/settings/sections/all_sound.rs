//! The Voice page's row for cancelling the echo of other apps too (spec 021 B28).

use photon_api::settings::Row;
use serde::{Deserialize, Serialize};

use super::voice::ECHO;
use crate::settings::{Setting, SettingsService};

pub(super) const ALL_SOUND: &str = "echo_all";

/// Whether what other apps play is cancelled as well. Not until asked for: it hears the
/// computer's whole sound, and with headphones there is nothing to cancel.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct KeptAllSound {
    pub(super) cancel: bool,
}

impl Setting for KeptAllSound {
    const KEY: &'static str = "cancel_all_sound";
}

/// What `settings` hold.
pub(super) fn kept(settings: &SettingsService) -> bool {
    settings.value::<KeptAllSound>().unwrap_or_default().cancel
}

/// Put the row, which is on when `cancel`, under the one for echo cancellation in `rows`.
pub(super) fn add_row(rows: &mut Vec<Row>, cancel: bool) {
    let Some(echo) = rows.iter().position(|row| row.id == ECHO) else {
        return;
    };
    let row = Row::toggle(ALL_SOUND, "Cancel games and music too", cancel).hint(
        "For speakers: what other apps play is kept out of your microphone as well. Photon \
         hears the computer's whole sound for it during a call, and sends none of it.",
    );
    rows.insert(echo.saturating_add(1), row);
}

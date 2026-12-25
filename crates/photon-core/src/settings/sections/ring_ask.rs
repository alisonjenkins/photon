//! The calls page's row for asking before a call rings someone (spec 021 B36).

use photon_api::settings::Row;
use serde::{Deserialize, Serialize};

use super::calls::CallsPage;
use crate::settings::Setting;

pub(super) const RING_ASK: &str = "ring-ask";

/// Whether the user is asked before a call rings someone. Off until turned on: the check of
/// the devices already says who rings.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct KeptRingAsk {
    pub(super) ask: bool,
}

impl Setting for KeptRingAsk {
    const KEY: &'static str = "ring_ask";
}

impl CallsPage {
    /// Whether the user wants to be asked before a call rings someone.
    pub(crate) fn asks_before_ringing(&self) -> bool {
        self.kept_in().value::<KeptRingAsk>().unwrap_or_default().ask
    }

    pub(super) fn ring_ask_row(&self) -> Row {
        Row::toggle(
            RING_ASK,
            "Ask before a call rings someone",
            self.asks_before_ringing(),
        )
        .hint("For calls that start without the device check, which says who rings.")
    }
}

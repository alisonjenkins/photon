//! The Calls page's rows for the list of people over other windows (B15).

use photon_api::settings::Edit;
use photon_api::settings::Row;
use photon_api::settings::SettingsEditError;
use photon_platform::overlay::Corner;
use serde::{Deserialize, Serialize};

use super::calls::unknown_row;
use crate::call_overlay::{CallOverlay, Listed};
use crate::settings::{Applied, Setting, SettingsError, SettingsService};

/// Who is listed.
pub(super) const OVERLAY: &str = "call-overlay";
/// Where the list is.
pub(super) const OVERLAY_CORNER: &str = "call-overlay-corner";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum KeptListed {
    #[default]
    Nobody,
    Talking,
    Everyone,
}

impl KeptListed {
    /// Each of them, in the order they are offered.
    const ALL: [Self; 3] = [Self::Nobody, Self::Talking, Self::Everyone];

    const fn listed(self) -> Listed {
        match self {
            Self::Nobody => Listed::Nobody,
            Self::Talking => Listed::Talking,
            Self::Everyone => Listed::Everyone,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum KeptCorner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl KeptCorner {
    /// Each of them, in the order they are offered.
    const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];

    const fn corner(self) -> Corner {
        match self {
            Self::TopLeft => Corner::TopLeft,
            Self::TopRight => Corner::TopRight,
            Self::BottomLeft => Corner::BottomLeft,
            Self::BottomRight => Corner::BottomRight,
        }
    }
}

/// Whom the overlay lists, and where. Off until asked for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct KeptOverlay {
    listed: KeptListed,
    corner: KeptCorner,
}

impl Setting for KeptOverlay {
    const KEY: &'static str = "call_overlay";
}

/// Have `overlay` do as `settings` say, and add its rows where the desktop has one.
pub(super) fn show(overlay: &CallOverlay, settings: &SettingsService, rows: &mut Vec<Row>) {
    let kept = settings.value::<KeptOverlay>().unwrap_or_default();
    overlay.choose(kept.listed.listed(), kept.corner.corner());
    if !overlay.is_offered() {
        return;
    }
    let place = |found: Option<usize>| found.unwrap_or_default();
    rows.push(
        Row::choice(
            OVERLAY,
            "Show who is in the call over other windows",
            ["Off", "People who are talking", "Everyone"],
            place(KeptListed::ALL.iter().position(|one| *one == kept.listed)),
        )
        .hint(
            "A small list over games and other windows while you use them. Clicks go through it. \
             Others see it if you share your whole screen.",
        ),
    );
    if kept.listed != KeptListed::Nobody {
        rows.push(Row::choice(
            OVERLAY_CORNER,
            "Corner for the list",
            ["Top left", "Top right", "Bottom left", "Bottom right"],
            place(KeptCorner::ALL.iter().position(|one| *one == kept.corner)),
        ));
    }
}

/// Keep what was picked in `row`.
///
/// # Errors
///
/// When the row has no such choice.
pub(super) fn pick(
    settings: &SettingsService,
    row: &str,
    edit: &Edit,
) -> Result<Result<Applied, SettingsError>, SettingsEditError> {
    let mut kept = settings.value::<KeptOverlay>().unwrap_or_default();
    let Edit::Choose(index) = edit else {
        return Err(unknown_row(row));
    };
    if row == OVERLAY {
        let listed = KeptListed::ALL.get(*index);
        kept.listed = *listed.ok_or_else(|| unknown_row(row))?;
    } else {
        let corner = KeptCorner::ALL.get(*index);
        kept.corner = *corner.ok_or_else(|| unknown_row(row))?;
    }
    Ok(settings.set(&kept))
}

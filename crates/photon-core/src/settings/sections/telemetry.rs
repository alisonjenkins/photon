//! The telemetry page: whether Photon is sending logs, traces and metrics to a collector, and
//! saving diagnostics by hand.
//!
//! Sending is opt-in and chosen before start-up, because logging starts before the app does.
//! The frontend reads where it goes and tells the core, which shows it or says how to turn it
//! on.

use photon_api::settings::Page;
use photon_api::settings::PageGroup;
use photon_api::settings::PageInfo;
use photon_api::settings::Row;
use photon_text::tr;

/// The page's place in the list.
pub const PAGE: PageInfo = PageInfo {
    id: "telemetry",
    title: "Telemetry",
    group: PageGroup::Computer,
    order: 80,
};

/// The variable that turns sending on, read at start-up.
pub use photon_api::settings::TELEMETRY_ENDPOINT_VARIABLE as ENDPOINT_VARIABLE;

/// The row of the "Save diagnostics" button.
pub const DIAGNOSTICS_ROW: &str = "diagnostics";
/// The "Save diagnostics" button.
pub const SAVE_ACTION: &str = "save";

/// The page for this run's `endpoint`; `None` while telemetry is not sent.
#[must_use]
pub fn page(endpoint: Option<&str>) -> Page {
    Page {
        info: PAGE,
        rows: rows(endpoint),
    }
}

/// The rows for `endpoint`.
#[must_use]
pub fn rows(endpoint: Option<&str>) -> Vec<Row> {
    let sending = endpoint.map_or_else(
        || {
            Row::value("otlp", "Sending", tr!("Off")).hint(tr!(
                "Opt-in: set {variable} to your own collector before starting Photon. Message content and keys are never sent.",
                variable = ENDPOINT_VARIABLE
            ))
        },
        |endpoint| {
            Row::value("otlp", "Sending to", endpoint).hint(
                "Logs, traces and call metrics go to your own OpenTelemetry collector. Message \
                 content and keys are never sent.",
            )
        },
    );
    vec![
        sending,
        Row::note(DIAGNOSTICS_ROW, "Diagnostics file")
            .hint("Recent logs and call details, with secrets removed. Ctrl+Shift+D.")
            .action(SAVE_ACTION, "Save diagnostics"),
    ]
}

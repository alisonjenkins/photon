//! The telemetry settings page, built by the core with no Bevy: where telemetry goes this
//! run, or how to send it, and the button that asks a frontend to save its diagnostics.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic)]

mod support;

use std::sync::Arc;

use photon_api::contract::events::Recorder;
use photon_api::events::{Event, EventSink, EventsApi};
use photon_api::settings::{Control, Edit, Row, SettingsApi};
use photon_core::FakeCore;
use support::{fake_client, fake_core};

fn telemetry_rows(core: &FakeCore) -> Vec<Row> {
    core.settings()
        .snapshot()
        .pages
        .iter()
        .find(|page| page.info.id == "telemetry")
        .map(|page| page.rows.clone())
        .expect("the core shows a telemetry page")
}

fn sending(core: &FakeCore) -> (Control, String) {
    telemetry_rows(core)
        .into_iter()
        .find(|row| row.id == "otlp")
        .map_or_else(
            || panic!("the telemetry page has an otlp row"),
            |row| (row.control, row.hint.unwrap_or_default()),
        )
}

#[test]
fn the_page_says_how_to_send_telemetry_until_the_frontend_names_an_endpoint() {
    let core = fake_core(&fake_client());
    let (control, hint) = sending(&core);
    assert_eq!(control, Control::Value("Off".to_owned()));
    assert!(
        hint.contains("OTEL_EXPORTER_OTLP_ENDPOINT"),
        "the hint names the variable that turns sending on: {hint}"
    );

    core.show_telemetry(Some("http://127.0.0.1:4318"));

    assert_eq!(
        sending(&core).0,
        Control::Value("http://127.0.0.1:4318".to_owned())
    );
}

#[test]
fn the_save_button_asks_the_frontend_to_save_its_diagnostics() {
    let core = fake_core(&fake_client());
    let recorder = Arc::new(Recorder::default());
    let sink: Arc<dyn EventSink> = Arc::<Recorder>::clone(&recorder);
    core.attach_events(sink);

    core.edit_setting("telemetry", "diagnostics", Edit::Action("save"))
        .expect("the save button is the core's");

    assert_eq!(recorder.events(), vec![Event::SaveDiagnostics]);
}

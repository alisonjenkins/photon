//! The OBS settings page, built by the core with no Bevy: its choices reach the config the
//! call's OBS share reads, and its copy buttons hand the text to the frontend's clipboard.
#![cfg(all(feature = "fake", target_os = "linux"))]
#![allow(clippy::expect_used)]

mod support;

use std::sync::Arc;

use photon_api::contract::events::Recorder;
use photon_api::events::{CopyText, Event, EventSink, EventsApi};
use photon_api::settings::{Edit, SettingsApi};
use support::{fake_client, fake_core};

#[test]
fn the_page_is_the_cores_and_copies_through_an_event() {
    let core = fake_core(&fake_client());
    let recorder = Arc::new(Recorder::default());
    let sink: Arc<dyn EventSink> = Arc::<Recorder>::clone(&recorder);
    core.attach_events(sink);
    assert!(
        core.settings()
            .snapshot()
            .pages
            .iter()
            .any(|page| page.info.id == "obs"),
        "the core shows an OBS page"
    );

    core.edit_setting("obs", "port", Edit::Number(9000))
        .expect("the port is the core's to change");
    assert_eq!(core.obs().shared().get().port, 9000);

    core.edit_setting("obs", "server", Edit::Action("copy_server"))
        .expect("copying the server is the core's");
    assert_eq!(
        recorder.events(),
        vec![Event::Copy(CopyText::new(
            "http://127.0.0.1:9000/whip".to_owned()
        ))]
    );
}

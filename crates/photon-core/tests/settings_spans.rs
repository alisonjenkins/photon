//! Constitution II for `SettingsApi`: an edit runs in its own span, which names what it edits.
//!
//! One test installs the global subscriber, so tracing's callsite cache cannot be filled by
//! a sibling test running with no subscriber.
#![allow(clippy::expect_used)]

use std::sync::Arc;

use photon_api::settings::{Edit, SettingsApi};
use photon_core::Core;
use photon_core::settings::{MemoryStorage, SettingsService};
use photon_observability_test::LogCapture;

#[test]
fn an_edit_runs_inside_a_span_naming_the_page_and_row() {
    let capture = LogCapture::new();
    capture.install_global();
    let storage = Arc::new(MemoryStorage::default());
    let service = SettingsService::new(storage, Some("/data".into()), || {});
    let core = Core::new(()).0.with_settings(service);

    core.edit_setting("streamer", "details", Edit::Toggle(false))
        .expect("edit applied");

    let span = capture
        .find_span("settings.edit")
        .expect("a settings.edit span");
    assert_eq!(span.field("page"), Some("streamer"));
    assert_eq!(span.field("row"), Some("details"));
}

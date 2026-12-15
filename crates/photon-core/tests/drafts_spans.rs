//! Constitution II for `DraftsApi`: edits and clears run in their own spans, and the text
//! of a draft reaches no span and no event.
//!
//! One test installs the global subscriber, so tracing's callsite cache cannot be filled by
//! a sibling test running with no subscriber.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used)]

use elementium_client::fake::FakeClient;
use elementium_observability_test::LogCapture;
use photon_api::DraftId;
use photon_api::drafts::{DraftEdit, DraftsApi};
use photon_core::{Core, FakeCore, FakePort};

const SECRET: &str = "a-private-sentence";

#[test]
fn edits_and_clears_run_in_spans_that_never_show_the_text() {
    let capture = LogCapture::new();
    capture.install_global();
    let (core, _entry): (FakeCore, _) = Core::new(FakePort::new(FakeClient::new()));

    core.edit_draft(
        &DraftId::SearchQuery,
        DraftEdit::ReplaceAll(SECRET.to_owned()),
    )
    .expect("edit");
    core.clear_draft(&DraftId::SearchQuery);

    for name in ["drafts.edit", "drafts.clear"] {
        assert!(
            capture.find_span(name).is_some(),
            "no {name} span: {:?}",
            capture.spans()
        );
    }
    for event in capture.events() {
        assert!(!format!("{event:?}").contains(SECRET), "{event:?}");
    }
    for span in capture.spans() {
        assert!(!format!("{span:?}").contains(SECRET), "{span:?}");
    }
}

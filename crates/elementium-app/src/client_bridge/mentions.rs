//! The bridge for the mention list: tells the core where the composer's caret is, so it can
//! find the `@` being typed, and runs the members read the core asks for when a list opens.

use bevy::prelude::*;
use bevy::text::{EditableText, LayoutCx};
use photon_api::DraftId;
use photon_api::drafts::DraftsApi;

use super::ClientHandle;
use super::session::SessionDriver;
use crate::runtime::AsyncBridge;
use crate::ui::composer::ComposerInput;
use crate::ui::draft_sync::DraftField;

/// Where the caret is in the composer. With no text layout (a headless app) edits are never
/// applied, so the caret is taken to be at the end.
fn caret(input: &EditableText, text_len: usize, laid_out: bool) -> usize {
    if laid_out {
        input.editor().raw_selection().focus().index().min(text_len)
    } else {
        text_len
    }
}

/// The composer's text or caret moved: tell the core. Run after the draft sync, so the core's
/// draft holds the text the caret is in.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub fn follow_caret(
    inputs: Query<(&EditableText, &DraftField), With<ComposerInput>>,
    layout: Option<Res<LayoutCx>>,
    client: Option<Res<ClientHandle>>,
    driver: Option<Res<SessionDriver>>,
    bridge: Option<Res<AsyncBridge>>,
    mut told: Local<Option<(DraftId, String, usize)>>,
) {
    let (Some(client), Some(driver), Some(bridge)) = (client, driver, bridge) else {
        return;
    };
    let Some((input, field)) = inputs.iter().next() else {
        return;
    };
    let (Some(id), Some(session)) = (field.bound(), driver.signed_in()) else {
        return;
    };
    let text = input.value().to_string();
    let at = caret(input, text.len(), layout.is_some());
    if told.as_ref().is_some_and(|(was_id, was_text, was_at)| {
        was_id == id && *was_text == text && *was_at == at
    }) {
        return;
    }
    if let Some(read) = client.core().mention_caret(session, id, at) {
        // The core publishes the list when the read ends; nothing is left to do here.
        bridge.spawn(read, |(), _: &mut World| {});
    }
    *told = Some((id.clone(), text, at));
}

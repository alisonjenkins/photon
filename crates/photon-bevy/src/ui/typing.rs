//! Typing notices, both ways.
//!
//! The composer hands its draft to the core, which tells the open room when this account
//! starts and stops typing; [`typing_line`] words who else is typing for the line above the
//! composer.

use std::time::Duration;

use bevy::prelude::*;
use photon_api::Millis;
use photon_api::timeline::TimelineApi;

use crate::client_bridge::ClientHandle;
use crate::runtime::AsyncBridge;
use crate::ui::composer::ComposerInput;
use crate::ui::draft_sync::{DraftField, DraftSyncSet};

/// The composer's typing notices. No rendering.
#[derive(Debug, Default, Clone, Copy)]
pub struct TypingPlugin;

impl Plugin for TypingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, notice_typing.after(DraftSyncSet));
    }
}

fn millis(elapsed: Duration) -> Millis {
    Millis(u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
}

/// Hand the core the composer's draft as it is this frame; the core sends a notice when one
/// is due. Unchanged text says nothing, so asking every frame costs nothing.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn notice_typing(
    client: Option<Res<ClientHandle>>,
    bridge: Option<Res<AsyncBridge>>,
    time: Res<Time>,
    fields: Query<&DraftField, With<ComposerInput>>,
) {
    let (Some(client), Some(bridge)) = (client, bridge) else {
        return;
    };
    let Some(draft) = fields.iter().find_map(DraftField::bound) else {
        return;
    };
    if let Some(notice) = client.core().notice_typing(draft, millis(time.elapsed())) {
        bridge.run(notice);
    }
}

/// "Alice is typing…", "Alice and Bob are typing…", "Alice, Bob and Carol are typing…" or
/// "Alice, Bob and 3 others are typing…"; `None` when nobody is.
#[must_use]
pub fn typing_line(names: &[String]) -> Option<String> {
    match names {
        [] => None,
        [one] => Some(format!("{one} is typing…")),
        [one, two] => Some(format!("{one} and {two} are typing…")),
        [one, two, three] => Some(format!("{one}, {two} and {three} are typing…")),
        [one, two, rest @ ..] => Some(format!(
            "{one}, {two} and {} others are typing…",
            rest.len()
        )),
    }
}

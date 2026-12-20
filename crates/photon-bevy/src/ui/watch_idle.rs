//! While a screen is watched, the controls step aside when the mouse rests.
//!
//! When to step aside is the core's (`CallApi::watch_activity`, spec 017 T025): this system
//! reports each frame's input and whether a screen is watched, and copies the core's
//! `WatchVm::calm` into [`WatchCalm`]. Once on, the call bar, the watched screen's name pill
//! and the pointer hide, leaving the picture, the faces over it and nothing else. Any input
//! brings them back. Out of a watch party it is always off.
//!
//! No frame runs to time the rest: the core says when the controls are due to hide, the
//! system asks [`NextFrame`] for a frame then, and input wakes the app on its own.

use std::time::Duration;

use bevy::input::keyboard::KeyboardInput;
use bevy::input::mouse::{MouseButtonInput, MouseWheel};
use bevy::platform::time::Instant;
use bevy::prelude::*;
use bevy::window::{CursorOptions, PrimaryWindow};
use photon_api::Millis;
use photon_api::calls::CallApi as _;

use crate::call::stage::ShownFocus;
use crate::client_bridge::ClientHandle;
use crate::redraw::NextFrame;

/// Whether the watch party's controls are hidden, because the mouse is resting.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct WatchCalm(pub bool);

/// The start the reports to the core are timed from.
///
/// Read from the wall clock, not `Time<Real>`: after the app has slept, the first frame's
/// `Time` still says when the frame before it began, which would count the whole sleep as rest.
#[derive(Debug)]
struct Started(Instant);

impl Default for Started {
    fn default() -> Self {
        Self(Instant::now())
    }
}

/// Keeps [`WatchCalm`] current from the input, the stage and the core.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
fn settle(
    (mut moves, mut buttons, mut wheels, mut keys): (
        MessageReader<CursorMoved>,
        MessageReader<MouseButtonInput>,
        MessageReader<MouseWheel>,
        MessageReader<KeyboardInput>,
    ),
    view: Res<ShownFocus>,
    client: Option<Res<ClientHandle>>,
    started: Local<Started>,
    mut next: Option<ResMut<NextFrame>>,
    mut shown: ResMut<WatchCalm>,
) {
    // Every reader is drained, so old input never counts again.
    let input = [
        moves.read().count(),
        buttons.read().count(),
        wheels.read().count(),
        keys.read().count(),
    ]
    .iter()
    .any(|count| *count > 0);
    let Some(client) = client else { return };
    let since = started.0.elapsed();
    let now = Millis(u64::try_from(since.as_millis()).unwrap_or(u64::MAX));
    let core = client.core();
    if let (Some(wait), Some(next)) = (core.watch_activity(view.watch, input, now), next.as_mut())
    {
        next.within(Duration::from_millis(wait.0));
    }
    let wanted = core.watch().snapshot().calm;
    if shown.0 != wanted {
        shown.0 = wanted;
    }
}

/// Hides the pointer over the window while the controls are hidden.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn hide_pointer(calm: Res<WatchCalm>, mut cursors: Query<&mut CursorOptions, With<PrimaryWindow>>) {
    if !calm.is_changed() {
        return;
    }
    for mut cursor in &mut cursors {
        if cursor.visible == calm.0 {
            cursor.visible = !calm.0;
        }
    }
}

/// Hides the watch party's controls while the mouse rests. Needs the window and input plugins.
#[derive(Debug, Default, Clone, Copy)]
pub struct WatchCalmPlugin;

impl Plugin for WatchCalmPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WatchCalm>()
            .init_resource::<ShownFocus>()
            // Before `Update`, so every view that steps aside sees the same answer this frame.
            .add_systems(
                PreUpdate,
                (settle, hide_pointer)
                    .chain()
                    .after(bevy::input::InputSystems),
            );
    }
}

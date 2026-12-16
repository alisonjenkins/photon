//! Waiting in the call tests. `CallOwner::call` reads the call task's live report, while the
//! app's call resources are copies `publish_status` takes once per update; a report can land
//! between the copy and a test's check. `run_until` waits until both agree, so a test that
//! reads one and then the other sees a single report.

use std::time::{Duration, Instant};

use bevy::prelude::*;
use photon_bevy::call::controls::ControlsStatus;
use photon_bevy::call::members::{CallMembersRes, SpeakingRes};
use photon_bevy::call::mic_muted::MicMutedRes;
use photon_bevy::call::owner::CallOwner;
use photon_bevy::call::remote::RemoteMediaRes;
use photon_bevy::call::tiles::TileRoster;

/// Long enough for the slowest fake call to settle; a broken owner fails instead of hanging.
const DEADLINE: Duration = Duration::from_secs(8);

/// Updates until `done` holds and the app's call resources match the live report.
pub fn run_until(app: &mut App, done: impl Fn(&World) -> bool) -> bool {
    let deadline = Instant::now() + DEADLINE;
    while Instant::now() < deadline {
        app.update();
        if done(app.world()) && copies_current(app.world()) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

/// Whether every call resource the app copies equals the call's latest report. An app with no
/// call owner has nothing to copy.
pub fn copies_current(world: &World) -> bool {
    let Some(owner) = world.get_resource::<CallOwner>() else {
        return true;
    };
    let (_, live) = owner.shared().detail();
    world.resource::<ControlsStatus>() == &ControlsStatus::from(live.controls)
        && world.resource::<CallMembersRes>().0 == live.members
        && world.resource::<SpeakingRes>().0 == live.speaking
        && world.resource::<MicMutedRes>().0 == live.mic_muted
        && world.resource::<RemoteMediaRes>().0 == live.remote
        && world.resource::<TileRoster>().matches(&live.tiles)
}

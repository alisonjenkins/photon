//! The bridge for a person's profile card: [`OpenProfileRequested`] and
//! [`CloseProfileRequested`] go to the core's `ProfilesApi`, and [`mirror_profile`] shows each
//! new card to the Bevy GUI's profile panel.

use bevy::prelude::*;
use photon_api::UserId;
use photon_api::frontend::{Frontend, ProfileView};
use photon_api::profiles::ProfilesApi;
use photon_api::timeline::TimelineApi;

use super::session::SessionDriver;
use super::{BridgeSet, ClientHandle};
use crate::frontend::BevyFrontend;
use crate::runtime::AsyncBridge;

/// Ask to open this person's profile card, seen from the open room.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct OpenProfileRequested {
    pub user_id: UserId,
}

/// Ask to close the profile card.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct CloseProfileRequested;

/// The version of the core's card that [`mirror_profile`] last copied.
#[derive(Resource, Debug, Default)]
struct ProfileMirrored(Option<u64>);

/// The profile bridge's systems, in [`BridgeSet`].
#[derive(Debug, Default, Clone, Copy)]
pub struct ProfileBridgePlugin;

impl Plugin for ProfileBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<OpenProfileRequested>()
            .add_message::<CloseProfileRequested>()
            .init_resource::<ProfileMirrored>()
            .add_systems(
                Update,
                (handle_open_profile, handle_close_profile, mirror_profile)
                    .chain()
                    .in_set(BridgeSet),
            );
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.open_profile", skip_all)]
fn handle_open_profile(
    mut requests: MessageReader<OpenProfileRequested>,
    client: Res<ClientHandle>,
    driver: Res<SessionDriver>,
    bridge: Res<AsyncBridge>,
) {
    let Some(request) = requests.read().last().cloned() else {
        return;
    };
    let Some(session) = driver.signed_in() else {
        tracing::debug!("profile asked for while signed out");
        return;
    };
    let core = client.core();
    let room = core.timeline().snapshot().room.clone();
    if let Some(fetch) = core.open_profile(session, request.user_id, room) {
        bridge.run(fetch);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn handle_close_profile(
    mut requests: MessageReader<CloseProfileRequested>,
    client: Res<ClientHandle>,
) {
    if requests.read().count() > 0 {
        client.core().close_profile();
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn mirror_profile(
    client: Res<ClientHandle>,
    mut seen: ResMut<ProfileMirrored>,
    mut gui: ResMut<BevyFrontend>,
) {
    let card = client.core().profile_card();
    let version = Some(card.version());
    if seen.0 != version {
        seen.0 = version;
        gui.profile()
            .show_profile(card.snapshot().as_ref().as_ref());
    }
}

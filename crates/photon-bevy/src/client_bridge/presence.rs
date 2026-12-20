//! The bridge for one's own presence: [`SetPresenceRequested`] goes to the core's
//! `ProfilesApi::set_presence`, and [`mirror_my_presence`] copies each new presence into
//! [`MyPresenceShown`] for one's own card's picker.

use bevy::prelude::*;
use photon_api::profiles::MyPresenceVm;
use photon_api::profiles::PresenceChoice;
use photon_api::profiles::ProfilesApi;

use super::session::SessionDriver;
use super::{BridgeSet, ClientHandle};
use crate::runtime::AsyncBridge;

/// Pick one's own presence.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetPresenceRequested(pub PresenceChoice);

/// One's own presence as the core last published it.
#[derive(Resource, Debug, Default)]
pub struct MyPresenceShown {
    pub presence: MyPresenceVm,
    version: Option<u64>,
}

/// The presence bridge's systems, in [`BridgeSet`].
#[derive(Debug, Default, Clone, Copy)]
pub struct PresenceBridgePlugin;

impl Plugin for PresenceBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<SetPresenceRequested>()
            .init_resource::<MyPresenceShown>()
            .add_systems(
                Update,
                (handle_set_presence, mirror_my_presence)
                    .chain()
                    .in_set(BridgeSet),
            );
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.set_presence", skip_all)]
fn handle_set_presence(
    mut requests: MessageReader<SetPresenceRequested>,
    client: Res<ClientHandle>,
    driver: Res<SessionDriver>,
    bridge: Res<AsyncBridge>,
) {
    let Some(SetPresenceRequested(choice)) = requests.read().last().copied() else {
        return;
    };
    let Some(session) = driver.signed_in() else {
        tracing::debug!("presence picked while signed out");
        return;
    };
    tracing::info!(choice = choice.label(), "setting own presence");
    bridge.run(client.core().set_presence(session, choice));
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn mirror_my_presence(client: Res<ClientHandle>, mut shown: ResMut<MyPresenceShown>) {
    let mine = client.core().my_presence();
    let version = Some(mine.version());
    if shown.version != version {
        shown.version = version;
        shown.presence = (*mine.snapshot()).clone();
    }
}

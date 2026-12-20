//! The bridge for a person's profile card: [`OpenProfileRequested`] and
//! [`CloseProfileRequested`] go to the core's `ProfilesApi`, and [`mirror_profile`] shows each
//! new card to the Bevy GUI's profile panel. [`SaveProfileRequested`] saves edits to one's own
//! profile, one after another, and answers with [`ProfileSaved`]. While a card is open, its
//! presence is fetched again once a minute.

use std::sync::Arc;

use bevy::prelude::*;
use photon_api::UserId;
use photon_api::frontend::{Frontend, ProfileView};
use photon_api::profiles::{ProfileEdit, ProfileSaveFailure, ProfilesApi};
use photon_api::timeline::TimelineApi;

use super::session::SessionDriver;
use super::{BridgeSet, ClientHandle};
use crate::frontend::BevyFrontend;
use crate::runtime::{AsyncBridge, Reply};

/// Ask to open this person's profile card, seen from the open room.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct OpenProfileRequested {
    pub user_id: UserId,
}

/// Ask to close the profile card.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct CloseProfileRequested;

/// Save these edits to one's own profile, in order. A save while one runs is dropped.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct SaveProfileRequested {
    pub edits: Vec<ProfileEdit>,
}

/// A [`SaveProfileRequested`] ended: every edit saved, or the first that was not.
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct ProfileSaved(pub Result<(), ProfileSaveFailure>);

/// The save on its way, if any.
#[derive(Resource, Default)]
struct ProfileSaving(Option<Reply<Result<(), ProfileSaveFailure>>>);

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
            .add_message::<SaveProfileRequested>()
            .add_message::<ProfileSaved>()
            .init_resource::<ProfileMirrored>()
            .init_resource::<ProfileSaving>()
            .add_systems(
                Update,
                (
                    handle_open_profile,
                    handle_close_profile,
                    handle_save_profile,
                    finish_save,
                    mirror_profile,
                )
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
    // Keep the card's presence fresh while it is open. The core hands out one refresh at a
    // time, so a loop still running for an earlier card carries on for this one and this
    // loop ends at once; once the card closes the core hands out none and the loop ends.
    let refresher = Arc::clone(core);
    bridge.run(async move {
        while let Some(refresh) = refresher.presence_refresh() {
            refresh.await;
        }
    });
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
#[tracing::instrument(name = "client_bridge.save_profile", skip_all)]
fn handle_save_profile(
    mut requests: MessageReader<SaveProfileRequested>,
    client: Res<ClientHandle>,
    driver: Res<SessionDriver>,
    bridge: Res<AsyncBridge>,
    mut saving: ResMut<ProfileSaving>,
    mut saved: MessageWriter<ProfileSaved>,
) {
    let Some(request) = requests.read().last().cloned() else {
        return;
    };
    if saving.0.is_some() {
        tracing::debug!("a profile save is already on its way");
        return;
    }
    let Some(session) = driver.signed_in() else {
        saved.write(ProfileSaved(Err(ProfileSaveFailure::NotSignedIn)));
        return;
    };
    tracing::info!(fields = request.edits.len(), "saving profile");
    let core = client.core();
    let pending: Vec<_> = request
        .edits
        .into_iter()
        .map(|edit| core.save_profile(session, edit))
        .collect();
    saving.0 = Some(bridge.request(async move {
        for save in pending {
            save.await?;
        }
        Ok(())
    }));
}

fn finish_save(mut saving: ResMut<ProfileSaving>, mut saved: MessageWriter<ProfileSaved>) {
    let Some(reply) = saving.0.as_mut() else {
        return;
    };
    let result = match reply.try_take() {
        Ok(None) => return,
        Ok(Some(result)) => result,
        Err(_) => Err(ProfileSaveFailure::Failed {
            reason: "the save stopped".to_owned(),
        }),
    };
    saving.0 = None;
    saved.write(ProfileSaved(result));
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

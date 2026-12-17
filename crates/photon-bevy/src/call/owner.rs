//! The owner of the call session in the running app (US1, T107 driver).
//!
//! [`CallOwnerPlugin`] reads [`CallJoinRequested`] and [`CallControlMsg`] and hands each to
//! the core's call service, [`CallShared`], which runs each call as one task on the
//! [`AsyncBridge`] executor. The task itself, [`run_call`], lives in the core; Bevy talks to
//! it by message passing only: controls go in through the service, and the service carries
//! the call's detail out. `publish_status` only mirrors what the core published into Bevy
//! resources; where the call stands is read from the service itself, through [`CallOwner::call`].
//!
//! What each call is built from is a [`CallBuilder`]. The real one needs a homeserver HTTP
//! adapter and a room-membership feed that the client does not expose yet, so the app runs
//! [`UnwiredCallBuilder`], which fails the call with a logged reason; under the `fake` feature
//! [`fake::FakeCallBuilder`] runs the same task over the platform fakes.

use std::sync::Arc;

use bevy::prelude::*;
use photon_api::Frontend;
use photon_api::calls::CallFailure;
use photon_api::frontend::CallView;

use super::controls::{CallControlMsg, ControlsPlugin, ControlsStatus};
use super::members::{CallMembersRes, SpeakingRes};
use super::mic_muted::MicMutedRes;
pub use super::participants::{JoinEpoch, Joined, ParticipantsPort};
use super::remote::RemoteMediaRes;
use super::tiles::TileRoster;
use super::{CallJoinRequested, CallPlugin, CoreCallStatus};
use crate::client_bridge::ClientHandle;
use crate::frontend::BevyFrontend;
use crate::runtime::AsyncBridge;
pub use photon_core::CallShared;
pub use photon_core::call::owner::{
    CallBuilder, CallParts, UnwiredCallBuilder, fail_until_left, joining, run_call,
};

/// The Bevy side of the call owner: the builder of each call task and the call service that
/// runs it.
///
/// Once the app has a [`ClientHandle`], that service is the core's own, so a call started
/// here and one started through the core's `CallApi` are the same call.
#[derive(Resource)]
pub struct CallOwner {
    builder: Arc<dyn CallBuilder>,
    status: Arc<CallShared>,
}

impl CallOwner {
    #[must_use]
    pub fn new(builder: Arc<dyn CallBuilder>) -> Self {
        Self {
            builder,
            status: Arc::new(CallShared::new()),
        }
    }

    /// Where the call stands, read from the core's service: the one copy of it.
    #[must_use]
    pub fn call(&self) -> CoreCallStatus {
        self.status.detail().1.call
    }

    /// The core's call service this owner hands requests to.
    #[must_use]
    pub const fn shared(&self) -> &Arc<CallShared> {
        &self.status
    }
}

/// Registers [`CallOwner`] and the systems that feed it. Add [`crate::runtime::RuntimePlugin`]
/// too: without the async bridge a join request is refused with a warning.
pub struct CallOwnerPlugin {
    builder: Arc<dyn CallBuilder>,
}

impl CallOwnerPlugin {
    #[must_use]
    pub fn new(builder: impl CallBuilder) -> Self {
        Self {
            builder: Arc::new(builder),
        }
    }
}

impl Plugin for CallOwnerPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<CallPlugin>() {
            app.add_plugins(CallPlugin);
        }
        if !app.is_plugin_added::<ControlsPlugin>() {
            app.add_plugins(ControlsPlugin);
        }
        app.init_resource::<TileRoster>()
            .init_resource::<CallMembersRes>()
            .init_resource::<SpeakingRes>()
            .init_resource::<MicMutedRes>()
            .init_resource::<RemoteMediaRes>()
            .init_resource::<BevyFrontend>()
            .insert_resource(CallOwner::new(Arc::clone(&self.builder)))
            .add_systems(
                Update,
                (
                    wire_calls,
                    start_calls,
                    forward_requests,
                    publish_status,
                    show_call,
                )
                    .chain(),
            );
    }
}

/// Adopt the core's call service once the app has a client, and wire whichever service the
/// owner holds to run call tasks on the async bridge. An app with no client, as in headless
/// call tests, keeps a service of its own.
#[allow(clippy::needless_pass_by_value)]
fn wire_calls(
    mut owner: ResMut<CallOwner>,
    bridge: Option<Res<AsyncBridge>>,
    client: Option<Res<ClientHandle>>,
) {
    if let Some(client) = client
        && !Arc::ptr_eq(&owner.status, client.core().calls())
    {
        tracing::debug!("the call owner adopts the core's call service");
        owner.status = Arc::clone(client.core().calls());
    }
    if owner.status.is_wired() {
        return;
    }
    let Some(bridge) = bridge else {
        return;
    };
    let spawner = bridge.spawner();
    owner.status.wire(
        Arc::clone(&owner.builder),
        Arc::new(move |task| spawner.spawn(task)),
    );
}

#[allow(clippy::needless_pass_by_value)]
fn start_calls(mut joins: MessageReader<CallJoinRequested>, owner: Res<CallOwner>) {
    for join in joins.read() {
        match owner.status.start(&join.room_id) {
            Ok(()) => {}
            Err(CallFailure::Busy) => {
                tracing::warn!(room_id = %join.room_id, "ignoring join: a call is already held; leave it first");
            }
            Err(failure) => {
                tracing::warn!(room_id = %join.room_id, %failure, "ignoring join");
            }
        }
    }
}

#[allow(clippy::needless_pass_by_value)]
fn forward_requests(mut requests: MessageReader<CallControlMsg>, owner: Res<CallOwner>) {
    for request in requests.read() {
        owner.status.send(request.0.clone());
    }
}

#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
fn publish_status(
    owner: Res<CallOwner>,
    mut controls: ResMut<ControlsStatus>,
    mut roster: ResMut<TileRoster>,
    mut members: ResMut<CallMembersRes>,
    mut speaking: ResMut<SpeakingRes>,
    mut mic_muted: ResMut<MicMutedRes>,
    mut remote: ResMut<RemoteMediaRes>,
    mut seen: Local<(usize, u64)>,
) {
    let (revision, detail) = owner.status.detail();
    // The service changes once, when the owner adopts the core's; its revisions start over.
    let seen_now = (Arc::as_ptr(&owner.status).addr(), revision);
    if seen_now == *seen {
        return;
    }
    *seen = seen_now;
    *controls = detail.controls.into();
    if members.0 != detail.members {
        members.0 = detail.members;
    }
    if speaking.0 != detail.speaking {
        speaking.0 = detail.speaking;
    }
    mic_muted.set_if_neq(MicMutedRes(detail.mic_muted));
    if remote.0 != detail.remote {
        remote.0 = detail.remote;
    }
    // `set` marks the roster changed, so it runs only when the tracks differ.
    if !roster.matches(&detail.tiles) {
        roster.set(detail.tiles);
    }
}

/// Shows the Bevy GUI each call view model the core publishes, once.
#[allow(clippy::needless_pass_by_value)]
fn show_call(
    owner: Res<CallOwner>,
    mut gui: ResMut<BevyFrontend>,
    mut seen: Local<Option<(usize, u64)>>,
) {
    let vm = owner.status.vm();
    // The service changes once, when the owner adopts the core's; its versions start over.
    let seen_now = Some((Arc::as_ptr(&owner.status).addr(), vm.version()));
    if seen_now == *seen {
        return;
    }
    *seen = seen_now;
    let shown = vm.snapshot();
    tracing::debug!(status = ?shown.status, "showing the call");
    gui.call().show_call(&shown);
}

/// The call builders over the platform fakes, for headless tests and a build with no network.
///
/// The harness is the core's; here its calls run with the app's screen share.
#[cfg(feature = "fake")]
pub mod fake {
    use std::sync::Arc;

    use elementium_platform::BoxFuture;
    use futures_channel::mpsc::UnboundedReceiver;
    use photon_native::share::control::AppShare;

    use super::{CallBuilder, CallShared};
    use crate::call::controls::CallControlRequest;
    use photon_core::call::owner::fake::FakeCallHarness as CoreHarness;
    pub use photon_core::call::owner::fake::InstalledKey;

    /// A fake call a test can watch and steer: the core's harness, run with the app's share.
    /// Reads and steers through the core's methods.
    #[derive(Clone, Default, Debug)]
    pub struct FakeCallHarness(CoreHarness);

    impl FakeCallHarness {
        /// A harness whose call starts with `participants` already in it.
        #[must_use]
        pub fn new(participants: Vec<elementium_platform::call_media::ParticipantId>) -> Self {
            Self(CoreHarness::new(participants))
        }
    }

    impl std::ops::Deref for FakeCallHarness {
        type Target = CoreHarness;

        fn deref(&self) -> &CoreHarness {
            &self.0
        }
    }

    impl CallBuilder for FakeCallHarness {
        fn run(
            &self,
            room_id: String,
            requests: UnboundedReceiver<CallControlRequest>,
            status: Arc<CallShared>,
        ) -> BoxFuture<'static, ()> {
            self.0.run_with::<AppShare>(room_id, requests, status)
        }
    }

    /// Runs each call over the fake media and devices, with one fake remote participant. Opens no
    /// device and no socket.
    #[derive(Debug, Clone, Copy, Default)]
    pub struct FakeCallBuilder;

    impl CallBuilder for FakeCallBuilder {
        fn run(
            &self,
            room_id: String,
            requests: UnboundedReceiver<CallControlRequest>,
            status: Arc<CallShared>,
        ) -> BoxFuture<'static, ()> {
            CoreHarness::with_default_peer().run_with::<AppShare>(room_id, requests, status)
        }
    }
}

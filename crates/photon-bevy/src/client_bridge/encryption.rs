//! The bridge for verification and recovery: messages the panels write, state they read.
//!
//! The logic lives in the core's `EncryptionApi`. Each system here hands a request to the
//! core with the session token the session driver holds; [`mirror_encryption`] copies every
//! new `EncryptionVm` into [`VerificationFlow`] and [`RecoveryFlow`], which the panels and
//! the tests still read.
//!
//! Secrets: a recovery key or passphrase travels only as a [`RecoveryKey`] (wiped on drop,
//! `Debug` redacted, not `Clone`). The new key a setup returns sits in
//! [`RecoveryFlow::new_key`] until the user dismisses it; nothing here logs it.

use bevy::prelude::*;
use elementium_client::{EncryptionStatus, RecoveryKey};
use photon_api::encryption::{EncryptionApi, EncryptionFailure, EncryptionVm, VerifyWith};

use super::session::SessionDriver;
use super::{BridgeSet, ClientHandle, SessionShown};
use crate::client_port::VerificationCommand;
use crate::runtime::{AsyncBridge, Reply, apply_completions};

pub use photon_api::encryption::{RecoveryBusy, VerificationSession};

/// Start a verification. The default asks this account's other sessions to verify this one.
#[derive(Message, Debug, Clone, Default)]
pub struct StartVerificationRequested {
    /// Verify the other person in this direct message instead.
    pub direct_room: Option<String>,
}

/// Take a step in the running verification.
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct VerificationCommandRequested(pub VerificationCommand);

/// Re-read the encryption status.
#[derive(Message, Debug, Clone, Copy, Default)]
pub struct RefreshEncryptionRequested;

/// Turn on recovery and key backup, optionally behind a passphrase. Not `Clone`.
#[derive(Message, Debug)]
pub struct SetupRecoveryRequested {
    pub passphrase: Option<RecoveryKey>,
}

/// Restore from a recovery key or passphrase. Not `Clone`.
#[derive(Message, Debug)]
pub struct RestoreRecoveryRequested(pub RecoveryKey);

/// Where verification stands.
#[derive(Resource, Debug, Default)]
pub struct VerificationFlow {
    pub session: Option<VerificationSession>,
    /// The request went out and no flow has begun yet.
    pub starting: bool,
    /// The direct message whose person was asked, while [`Self::starting`].
    pub starting_room: Option<String>,
    /// A step is in flight; further steps wait for it.
    pub busy: bool,
    pub error: Option<EncryptionFailure>,
}

/// Where recovery and key backup stand.
#[derive(Resource, Debug, Default)]
pub struct RecoveryFlow {
    /// `None` until the first read finishes.
    pub status: Option<EncryptionStatus>,
    pub busy: Option<RecoveryBusy>,
    /// The key a setup just made. Shown once, then dismissed; `Debug` redacts it.
    pub new_key: Option<RecoveryKey>,
    /// How many restores have succeeded.
    pub restored: u64,
    pub error: Option<EncryptionFailure>,
}

/// The view-model version the flows last copied. Both mirror systems share it, so a change is
/// copied once and never over what a panel wrote since.
#[derive(Resource, Debug, Default)]
struct MirroredVersion(u64);

/// The systems that copy the core's encryption view-model into the flows. A system that acts
/// on a change of the flows once (the prompt for a device missing its keys) runs after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct EncryptionMirrorSet;

/// The encryption bridge's systems. Run after [`BridgeSet`].
#[derive(Debug, Default, Clone, Copy)]
pub struct EncryptionBridgePlugin;

impl Plugin for EncryptionBridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<StartVerificationRequested>()
            .add_message::<VerificationCommandRequested>()
            .add_message::<RefreshEncryptionRequested>()
            .add_message::<SetupRecoveryRequested>()
            .add_message::<RestoreRecoveryRequested>()
            .init_resource::<VerificationFlow>()
            .init_resource::<RecoveryFlow>()
            .init_resource::<MirroredVersion>()
            .init_resource::<SetupReplies>()
            .add_systems(
                Update,
                (
                    refresh_on_sign_in,
                    handle_start_verification,
                    handle_verification_command,
                    handle_refresh,
                    handle_setup,
                    handle_restore,
                    mirror_encryption.in_set(EncryptionMirrorSet),
                )
                    .chain()
                    .after(BridgeSet),
            )
            // First, behind the completions: what a call finished is in the flows before any
            // panel looks at them this frame, as when the completion wrote them itself.
            .add_systems(
                First,
                (
                    poll_encryption,
                    take_new_keys,
                    mirror_encryption.in_set(EncryptionMirrorSet),
                )
                    .chain()
                    .after(apply_completions),
            );
    }
}

const fn signed_in(shown: &SessionShown) -> bool {
    shown.is_signed_in()
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn refresh_on_sign_in(
    shown: Res<SessionShown>,
    client: Res<ClientHandle>,
    mut was: Local<bool>,
    mut refresh: MessageWriter<RefreshEncryptionRequested>,
    mut verification: ResMut<VerificationFlow>,
    mut recovery: ResMut<RecoveryFlow>,
) {
    let now = signed_in(&shown);
    if now && !*was {
        refresh.write(RefreshEncryptionRequested);
    } else if !now && *was {
        client.core().forget_encryption();
        *verification = VerificationFlow::default();
        *recovery = RecoveryFlow::default();
    }
    *was = now;
}

/// Take what the client reported: each status change, each step of a verification. Sign-in
/// reads the status once, often before the SDK has settled it (`Unknown`); a device found
/// missing its keys a moment later must still be prompted.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn poll_encryption(driver: Res<SessionDriver>, client: Res<ClientHandle>) {
    if let Some(token) = driver.signed_in() {
        client.core().poll_encryption(token);
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.start_verification", skip_all)]
fn handle_start_verification(
    mut requests: MessageReader<StartVerificationRequested>,
    driver: Res<SessionDriver>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    let Some(request) = requests.read().last().cloned() else {
        return;
    };
    let Some(token) = driver.signed_in() else {
        return;
    };
    let with = request
        .direct_room
        .map_or(VerifyWith::OwnSessions, |room_id| {
            VerifyWith::DirectMessage { room_id }
        });
    bridge.run(client.core().start_verification(token, with));
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.verification_command", skip_all)]
fn handle_verification_command(
    mut requests: MessageReader<VerificationCommandRequested>,
    driver: Res<SessionDriver>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    for request in requests.read() {
        let Some(token) = driver.signed_in() else {
            continue;
        };
        bridge.run(client.core().verification_step(token, request.0));
    }
}

/// A refresh asked for before the session token is back from the sign-in waits for it.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn handle_refresh(
    mut requests: MessageReader<RefreshEncryptionRequested>,
    mut pending: Local<bool>,
    driver: Res<SessionDriver>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    if requests.read().count() > 0 {
        *pending = true;
    }
    if !*pending {
        return;
    }
    let Some(token) = driver.signed_in() else {
        return;
    };
    *pending = false;
    bridge.run(client.core().refresh_encryption(token));
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.setup_recovery", skip_all)]
fn handle_setup(
    mut requests: ResMut<Messages<SetupRecoveryRequested>>,
    driver: Res<SessionDriver>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
    mut setups: ResMut<SetupReplies>,
) {
    // Drained so each passphrase has one owner and is wiped when the future is done with it.
    for request in requests.drain() {
        let Some(token) = driver.signed_in() else {
            continue;
        };
        setups
            .0
            .push(bridge.request(client.core().setup_recovery(token, request.passphrase)));
    }
}

/// Recovery setups still running. Each answers with the key it made, which only the app holds.
#[derive(Resource, Default)]
struct SetupReplies(Vec<Reply<Result<RecoveryKey, EncryptionFailure>>>);

/// Show the key of each setup that answered. A failure needs nothing here: the core records it
/// in the view-model the flows mirror.
fn take_new_keys(mut setups: ResMut<SetupReplies>, mut recovery: ResMut<RecoveryFlow>) {
    setups.0.retain_mut(|reply| match reply.try_take() {
        Ok(None) => true,
        Ok(Some(Ok(key))) => {
            recovery.new_key = Some(key);
            false
        }
        Ok(Some(Err(_))) | Err(_) => false,
    });
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.restore_recovery", skip_all)]
fn handle_restore(
    mut requests: ResMut<Messages<RestoreRecoveryRequested>>,
    driver: Res<SessionDriver>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    for RestoreRecoveryRequested(key) in requests.drain() {
        let Some(token) = driver.signed_in() else {
            continue;
        };
        let restore = client.core().restore_recovery(token, key);
        bridge.run(async move {
            // The core records failures in the recovery view-model; Busy means another run reports.
            let _ = restore.await;
        });
    }
}

/// Copy the core's encryption view-model into the two flows when it changed. The flows keep
/// what only the app holds: the key a setup just made. Runs at the start of the frame, for
/// what finished meanwhile, and after the handlers, for what they published.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
fn mirror_encryption(
    client: Res<ClientHandle>,
    mut seen: ResMut<MirroredVersion>,
    mut verification: ResMut<VerificationFlow>,
    mut recovery: ResMut<RecoveryFlow>,
) {
    let shown = client.core().encryption();
    let version = shown.version();
    if seen.0 == version {
        return;
    }
    seen.0 = version;
    let vm: std::sync::Arc<EncryptionVm> = shown.snapshot();
    verification.session.clone_from(&vm.verification.session);
    verification.starting = vm.verification.starting;
    verification
        .starting_room
        .clone_from(&vm.verification.starting_room);
    verification.busy = vm.verification.busy;
    verification.error.clone_from(&vm.verification.error);
    recovery.status.clone_from(&vm.status);
    recovery.busy = vm.recovery.busy;
    recovery.restored = vm.recovery.restored;
    recovery.error.clone_from(&vm.recovery.error);
}

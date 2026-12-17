//! Sign-in, restore, sign-out and the end of a session, through the core's `SessionApi`.
//!
//! [`SessionControl`] hands a sign-in, single sign-on or restore to the core with the session
//! token the driver holds, and puts the token the core hands back where the next request finds
//! it. Sign-out still goes by message. [`AuthState`] and [`SignInError`] are a mirror of the
//! core's `SessionVm`: [`mirror_session`] copies each new snapshot into them.
//!
//! Secrets: the password is moved from the panel into [`SessionControl::sign_in_password`] and
//! on into the core's call; nothing holds a second copy and nothing logs it.

use bevy::ecs::system::SystemParamValidationError;
use bevy::ecs::system::{SystemParam, SystemState};
use bevy::prelude::*;
use photon_api::session::{
    Session, SessionApi, SessionFailure, SessionPoll, SessionSlot, SessionState, SignInFailed,
    SignedIn, SignedOut, SignedOutAgain, SsoSignIn,
};

use super::{
    AuthState, AutoRestoreRequested, ClientHandle, LoadRoomList, RestoreRequested, SessionShown,
    SignInError, SignInRequested, SignOutRequested, SsoPress, SsoSignInRequested,
    forget_signed_in_state, sso_press,
};
use crate::client_port::{AccountInfo, PasswordSignIn};
use crate::runtime::AsyncBridge;

/// The session token the app holds, and what it needs to mirror the core's view-model.
#[derive(Resource, Default)]
pub struct SessionDriver {
    /// `None` while a call to the core holds the token.
    slot: Option<SessionSlot>,
    started: bool,
    /// The view-model version [`AuthState`] last copied.
    mirrored: u64,
    /// A single sign-on waits on the browser.
    sso_running: bool,
    /// A press that cancelled the waiting single sign-on; it starts when that one ends.
    replace_with: Option<SsoSignIn>,
}

impl SessionDriver {
    /// Take the core's first session token, once.
    fn start(&mut self, client: &ClientHandle) {
        if self.started {
            return;
        }
        self.started = true;
        self.slot = client.take_entry().map(SessionSlot::SignedOut);
        self.mirrored = client.1.session().version();
    }

    fn take_signed_out(&mut self) -> Option<Session<SignedOut>> {
        match self.slot.take()? {
            SessionSlot::SignedOut(session) => Some(session),
            other @ SessionSlot::SignedIn(_) => {
                self.slot = Some(other);
                None
            }
        }
    }

    /// The signed-in token, for the calls that only borrow it. `None` while a call that
    /// takes it holds it.
    pub(super) const fn signed_in(&self) -> Option<&Session<SignedIn>> {
        match &self.slot {
            Some(SessionSlot::SignedIn(session)) => Some(session),
            _ => None,
        }
    }

    fn take_signed_in(&mut self) -> Option<Session<SignedIn>> {
        match self.slot.take()? {
            SessionSlot::SignedIn(session) => Some(session),
            other @ SessionSlot::SignedOut(_) => {
                self.slot = Some(other);
                None
            }
        }
    }
}

/// Hand the driver its first session token, once, before any request needs it.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub fn start_session(client: Res<ClientHandle>, mut driver: ResMut<SessionDriver>) {
    driver.start(&client);
}

fn finish_sign_in(result: Result<Session<SignedIn>, SignInFailed>, world: &mut World) {
    let mut driver = world.resource_mut::<SessionDriver>();
    driver.slot = Some(match result {
        Ok(session) => SessionSlot::SignedIn(session),
        Err(failed) => SessionSlot::SignedOut(failed.session),
    });
}

fn start_sso(
    driver: &mut SessionDriver,
    client: &ClientHandle,
    bridge: &AsyncBridge,
    request: SsoSignIn,
) {
    let Some(session) = driver.take_signed_out() else {
        return;
    };
    driver.sso_running = true;
    bridge.spawn(client.1.sign_in_sso(session, request), finish_sso);
}

fn finish_sso(result: Result<Session<SignedIn>, SignInFailed>, world: &mut World) {
    let replacement = {
        let mut driver = world.resource_mut::<SessionDriver>();
        driver.sso_running = false;
        match result {
            Ok(session) => {
                driver.replace_with = None;
                driver.slot = Some(SessionSlot::SignedIn(session));
                None
            }
            Err(failed) => {
                driver.slot = Some(SessionSlot::SignedOut(failed.session));
                driver.replace_with.take()
            }
        }
    };
    let Some(request) = replacement else {
        return;
    };
    world.resource_scope(|world, bridge: Mut<AsyncBridge>| {
        let client = world.resource::<ClientHandle>().clone();
        let mut driver = world.resource_mut::<SessionDriver>();
        start_sso(&mut driver, &client, &bridge, request);
    });
}

/// Asks the core to sign in, by direct call: what a panel, the start-up or a test control takes
/// as a parameter instead of writing a request message.
///
/// A request while a sign-in or a sign-out runs is dropped, as is one the driver holds no
/// signed-out token for. The password is moved into the core's call, never cloned or logged.
#[derive(SystemParam)]
pub struct SessionControl<'w> {
    driver: ResMut<'w, SessionDriver>,
    shown: Res<'w, SessionShown>,
    client: Res<'w, ClientHandle>,
    bridge: Res<'w, AsyncBridge>,
}

impl SessionControl<'_> {
    /// Run `ask` with the control, for a caller that holds the whole world rather than being a
    /// system.
    ///
    /// # Errors
    /// The world lacks a resource the control needs, as when the client bridge is not added.
    pub fn apply<R>(
        world: &mut World,
        ask: impl FnOnce(&mut SessionControl<'_>) -> R,
    ) -> Result<R, SystemParamValidationError> {
        let mut state = SystemState::<SessionControl>::new(world);
        let mut control = state.get_mut(world)?;
        Ok(ask(&mut control))
    }

    /// Sign in with a password. One attempt at a time: while a sign-in or sign-out runs,
    /// `request` drops here and its password is zeroed.
    #[tracing::instrument(name = "client_bridge.sign_in", skip_all)]
    pub fn sign_in_password(&mut self, request: PasswordSignIn) {
        self.driver.start(&self.client);
        if self.shown.is_busy() {
            return;
        }
        let Some(session) = self.driver.take_signed_out() else {
            return;
        };
        self.bridge.spawn(
            self.client.1.sign_in_password(session, request),
            finish_sign_in,
        );
    }

    /// Sign in through the homeserver's single sign-on. A press while one waits on the browser
    /// cancels it and starts this one in its place.
    #[tracing::instrument(name = "client_bridge.sso_sign_in", skip_all)]
    pub fn sign_in_sso(&mut self, request: SsoSignIn) {
        self.driver.start(&self.client);
        match sso_press(&self.shown.vm().state, self.driver.sso_running) {
            SsoPress::Ignore => {}
            SsoPress::Replace => {
                tracing::info!("single sign-on pressed again; cancelling the waiting attempt");
                self.driver.replace_with = Some(request);
                self.client.1.replace_sign_in();
            }
            SsoPress::Start => start_sso(&mut self.driver, &self.client, &self.bridge, request),
        }
    }

    /// Sign in from the saved session the user asked for: finding none is said.
    pub fn restore(&mut self) {
        self.restore_saved(true);
    }

    /// Sign in from the saved session as the app starts: finding none is the normal first
    /// launch, so it is not shown as an error.
    pub fn restore_at_start(&mut self) {
        self.restore_saved(false);
    }

    #[tracing::instrument(name = "client_bridge.restore", skip(self))]
    fn restore_saved(&mut self, asked: bool) {
        self.driver.start(&self.client);
        if !self.shown.is_signed_out() {
            return;
        }
        let Some(session) = self.driver.take_signed_out() else {
            return;
        };
        self.bridge.spawn(
            self.client.1.restore(session),
            move |slot, world: &mut World| {
                // Finding nothing saved is the normal first launch; only a restore the user
                // asked for says so.
                let nothing_saved = matches!(slot, SessionSlot::SignedOut(_))
                    && world
                        .resource::<ClientHandle>()
                        .1
                        .session()
                        .snapshot()
                        .state
                        == SessionState::SignedOut;
                world.resource_mut::<SessionDriver>().slot = Some(slot);
                if asked && nothing_saved {
                    world.resource_mut::<SignInError>().0 = Some(SessionFailure::NoSavedSession);
                }
            },
        );
    }
}

// Until the panels call [`SessionControl`] themselves, the request messages are forwarded to it.
pub fn handle_sign_in(
    mut requests: ResMut<Messages<SignInRequested>>,
    mut control: SessionControl,
) {
    // Taking the requests out of the queue gives this system their one ownership; the
    // password is moved, never cloned.
    for SignInRequested(request) in requests.drain() {
        control.sign_in_password(request);
    }
}

pub fn handle_sso_sign_in(
    mut requests: MessageReader<SsoSignInRequested>,
    mut control: SessionControl,
) {
    for SsoSignInRequested(request) in requests.read() {
        control.sign_in_sso(request.clone());
    }
}

pub fn handle_restore(
    mut requests: MessageReader<RestoreRequested>,
    mut automatic: MessageReader<AutoRestoreRequested>,
    mut control: SessionControl,
) {
    let asked = requests.read().count() > 0;
    let started = automatic.read().count() > 0;
    if asked {
        control.restore();
    } else if started {
        control.restore_at_start();
    }
}

// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
#[tracing::instrument(name = "client_bridge.sign_out", skip_all)]
pub fn handle_sign_out(
    mut requests: MessageReader<SignOutRequested>,
    auth: Res<AuthState>,
    mut driver: ResMut<SessionDriver>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    if requests.read().count() == 0 || !matches!(*auth, AuthState::SignedIn(_)) {
        return;
    }
    let Some(session) = driver.take_signed_in() else {
        return;
    };
    bridge.spawn(
        client.1.sign_out(session),
        |done: SignedOutAgain, world: &mut World| {
            world.resource_mut::<SessionDriver>().slot = Some(SessionSlot::SignedOut(done.session));
        },
    );
}

/// The homeserver ended the session: show the sign-in panel with the reason instead of
/// leaving a signed-in screen whose every request fails.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub fn poll_session_ended(
    auth: Res<AuthState>,
    mut driver: ResMut<SessionDriver>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    if !matches!(*auth, AuthState::SignedIn(_)) {
        return;
    }
    let Some(session) = driver.take_signed_in() else {
        return;
    };
    match client.1.poll_session_ended(session) {
        SessionPoll::Active(session) => driver.slot = Some(SessionSlot::SignedIn(session)),
        SessionPoll::Ended(cleanup) => {
            bridge.spawn(cleanup, |session, world: &mut World| {
                world.resource_mut::<SessionDriver>().slot = Some(SessionSlot::SignedOut(session));
            });
        }
    }
}

/// Copy the core's session view-model into [`AuthState`] and [`SignInError`] when it changed,
/// and do what each change brings: load the rooms on signing in, empty the signed-in screens
/// on leaving.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub fn mirror_session(
    client: Res<ClientHandle>,
    mut driver: ResMut<SessionDriver>,
    mut auth: ResMut<AuthState>,
    mut error: ResMut<SignInError>,
    mut shown: ResMut<SessionShown>,
    mut loads: MessageWriter<LoadRoomList>,
    mut commands: Commands,
) {
    let core = &client.1;
    let version = core.session().version();
    if driver.mirrored == version {
        return;
    }
    driver.mirrored = version;
    let vm = core.session().snapshot();
    let next = match &vm.state {
        SessionState::SignedOut | SessionState::Failed(_) => AuthState::SignedOut,
        SessionState::SigningIn => AuthState::SigningIn,
        SessionState::SigningOut => AuthState::SigningOut,
        SessionState::SignedIn => {
            let Some(user) = &vm.user else {
                return;
            };
            AuthState::SignedIn(AccountInfo {
                user_id: user.user_id.to_string(),
                session_id: user.session_id.clone(),
            })
        }
    };
    match &vm.state {
        SessionState::SignedIn => error.0 = None,
        SessionState::Failed(SessionFailure::Cancelled) => {}
        SessionState::Failed(failure) => error.0 = Some(failure.clone()),
        _ => {}
    }
    let was_signed_in = matches!(*auth, AuthState::SignedIn(_));
    let was_in_session = was_signed_in || matches!(*auth, AuthState::SigningOut);
    match &next {
        AuthState::SignedIn(_) if !was_signed_in => {
            loads.write(LoadRoomList);
        }
        AuthState::SignedOut if was_in_session => {
            commands.queue(forget_signed_in_state);
        }
        _ => {}
    }
    *auth = next;
    *shown = SessionShown((*vm).clone());
}

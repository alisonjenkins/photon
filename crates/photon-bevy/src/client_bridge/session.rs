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
    AuthState, ClientHandle, LoadRoomList, SessionShown, SignInError, SignOutRequested, SsoPress,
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
    /// The newest request that arrived when nothing was busy but the token was still out, since
    /// the core publishes a failure before the bridge hands the token back. It runs when the
    /// token returns.
    pending: Option<Request>,
}

/// A request to sign in or restore, held by [`SessionDriver`] until the session token returns.
// No `Debug`: the password must never reach a log.
enum Request {
    Password(PasswordSignIn),
    Sso(SsoSignIn),
    Restore { asked: bool },
}

impl Request {
    const fn kind(&self) -> &'static str {
        match self {
            Self::Password(_) => "password sign-in",
            Self::Sso(_) => "single sign-on",
            Self::Restore { .. } => "restore",
        }
    }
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

/// Put the token a call handed back where the next request finds it, then run the request
/// that arrived while it was out.
fn put_back(world: &mut World, slot: SessionSlot) {
    let pending = {
        let mut driver = world.resource_mut::<SessionDriver>();
        driver.slot = Some(slot);
        driver.pending.take()
    };
    let Some(request) = pending else {
        return;
    };
    if let Err(error) = SessionControl::apply(world, |control| control.dispatch(request)) {
        tracing::error!(%error, "a held session request could not run");
    }
}

fn finish_sign_in(result: Result<Session<SignedIn>, SignInFailed>, world: &mut World) {
    put_back(
        world,
        match result {
            Ok(session) => SessionSlot::SignedIn(session),
            Err(failed) => SessionSlot::SignedOut(failed.session),
        },
    );
}

fn finish_sso(result: Result<Session<SignedIn>, SignInFailed>, world: &mut World) {
    let slot = {
        let mut driver = world.resource_mut::<SessionDriver>();
        driver.sso_running = false;
        match result {
            Ok(session) => {
                driver.replace_with = None;
                SessionSlot::SignedIn(session)
            }
            Err(failed) => {
                if let Some(request) = driver.replace_with.take() {
                    driver.pending = Some(Request::Sso(request));
                }
                SessionSlot::SignedOut(failed.session)
            }
        }
    };
    put_back(world, slot);
}

/// Asks the core to sign in, by direct call: what a panel, the start-up or a test control takes
/// as a parameter instead of writing a request message.
///
/// A request while a sign-in or a sign-out runs is dropped. One that arrives when nothing runs
/// but the token is still out (the core publishes a failure before the bridge hands the token
/// back) is held, the newest only, and runs when the token returns. The password is moved into
/// the core's call, never cloned or logged.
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
            tracing::debug!("password sign-in dropped: a sign-in or sign-out is under way");
            return;
        }
        self.dispatch(Request::Password(request));
    }

    /// Sign in through the homeserver's single sign-on. A press while one waits on the browser
    /// cancels it and starts this one in its place.
    #[tracing::instrument(name = "client_bridge.sso_sign_in", skip_all)]
    pub fn sign_in_sso(&mut self, request: SsoSignIn) {
        self.driver.start(&self.client);
        match sso_press(&self.shown.vm().state, self.driver.sso_running) {
            SsoPress::Ignore => {
                tracing::debug!("single sign-on dropped: a sign-in or sign-out is under way");
            }
            SsoPress::Replace => {
                tracing::info!("single sign-on pressed again; cancelling the waiting attempt");
                self.driver.replace_with = Some(request);
                self.client.1.replace_sign_in();
            }
            SsoPress::Start => self.dispatch(Request::Sso(request)),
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
            tracing::debug!("restore dropped: not signed out");
            return;
        }
        self.dispatch(Request::Restore { asked });
    }

    /// Hand `request` to the core with the signed-out token, or hold it if the token is out.
    fn dispatch(&mut self, request: Request) {
        let Some(session) = self.driver.take_signed_out() else {
            self.hold(request);
            return;
        };
        match request {
            Request::Password(request) => self.bridge.spawn(
                self.client.1.sign_in_password(session, request),
                finish_sign_in,
            ),
            Request::Sso(request) => {
                self.driver.sso_running = true;
                self.bridge
                    .spawn(self.client.1.sign_in_sso(session, request), finish_sso);
            }
            Request::Restore { asked } => self.bridge.spawn(
                self.client.1.restore(session),
                move |slot, world: &mut World| {
                    // Finding nothing saved is the normal first launch; only a restore the
                    // user asked for says so.
                    let nothing_saved = matches!(slot, SessionSlot::SignedOut(_))
                        && world
                            .resource::<ClientHandle>()
                            .1
                            .session()
                            .snapshot()
                            .state
                            == SessionState::SignedOut;
                    if asked && nothing_saved {
                        world.resource_mut::<SignInError>().0 =
                            Some(SessionFailure::NoSavedSession);
                    }
                    put_back(world, slot);
                },
            ),
        }
    }

    /// Keep `request` for when the token returns, in place of any older one, which drops (a
    /// password zeroes). A signed-in token is no such wait: nothing will return, so it drops.
    fn hold(&mut self, request: Request) {
        let kind = request.kind();
        if self.driver.slot.is_some() {
            tracing::debug!(kind, "request dropped: the session is not signed out");
            return;
        }
        if self.driver.pending.replace(request).is_some() {
            tracing::debug!(kind, "request held; it replaces an older held request");
        } else {
            tracing::debug!(kind, "request held until the session token returns");
        }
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
            put_back(world, SessionSlot::SignedOut(done.session));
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
                put_back(world, SessionSlot::SignedOut(session));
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

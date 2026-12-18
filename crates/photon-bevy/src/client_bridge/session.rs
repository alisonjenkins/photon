//! Sign-in, restore, sign-out and the end of a session, through the core's `SessionApi`.
//!
//! [`SessionControl`] hands a sign-in, single sign-on or restore to the core with the session
//! token the driver holds, and puts the token the core hands back where the next request finds
//! it. Sign-out still goes by message. [`SessionShown`] and [`SignInError`] are a mirror of the
//! core's `SessionVm`: [`mirror_session`] copies each new snapshot into them.
//!
//! Secrets: the password is moved from the panel into [`SessionControl::sign_in_password`] and
//! on into the core's call; nothing holds a second copy and nothing logs it.

use bevy::ecs::system::SystemParamValidationError;
use bevy::ecs::system::{SystemParam, SystemState};
use bevy::prelude::*;
use futures_channel::oneshot::Canceled;
use photon_api::session::{
    Session, SessionApi, SessionFailure, SessionPoll, SessionSlot, SessionState, SignInFailed,
    SignedIn, SignedOut, SignedOutAgain, SsoSignIn,
};

use super::{
    ClientHandle, LoadRoomList, SessionShown, SignInError, SignOutRequested, SsoPress,
    forget_signed_in_state, sso_press,
};
use crate::client_port::PasswordSignIn;
use crate::runtime::{AsyncBridge, Reply};

/// The session token the app holds, and what it needs to mirror the core's view-model.
#[derive(Resource, Default)]
pub struct SessionDriver {
    /// `None` while a call to the core holds the token.
    slot: Option<SessionSlot>,
    /// The call that holds the token, and the reply that brings it back.
    returning: Option<Returning>,
    started: bool,
    /// The view-model version [`SessionShown`] last copied.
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

/// A call to the core that holds the session token until it answers.
enum Returning {
    SignIn(Reply<Result<Session<SignedIn>, SignInFailed>>),
    Sso(Reply<Result<Session<SignedIn>, SignInFailed>>),
    Restore {
        asked: bool,
        reply: Reply<SessionSlot>,
    },
    SignOut(Reply<SignedOutAgain>),
    Ended(Reply<Session<SignedOut>>),
}

/// What a [`Returning`] call answered.
enum Returned {
    SignIn(Result<Session<SignedIn>, SignInFailed>),
    Sso(Result<Session<SignedIn>, SignInFailed>),
    Restore { asked: bool, slot: SessionSlot },
    SignedOut(Session<SignedOut>),
}

impl Returning {
    const fn kind(&self) -> &'static str {
        match self {
            Self::SignIn(_) => "password sign-in",
            Self::Sso(_) => "single sign-on",
            Self::Restore { .. } => "restore",
            Self::SignOut(_) => "sign-out",
            Self::Ended(_) => "session-end cleanup",
        }
    }

    /// The call's answer once it has one. `Err` when the call was dropped and never will.
    fn try_take(&mut self) -> Result<Option<Returned>, Canceled> {
        Ok(match self {
            Self::SignIn(reply) => reply.try_take()?.map(Returned::SignIn),
            Self::Sso(reply) => reply.try_take()?.map(Returned::Sso),
            Self::Restore { asked, reply } => {
                let asked = *asked;
                reply
                    .try_take()?
                    .map(|slot| Returned::Restore { asked, slot })
            }
            Self::SignOut(reply) => reply
                .try_take()?
                .map(|done| Returned::SignedOut(done.session)),
            Self::Ended(reply) => reply.try_take()?.map(Returned::SignedOut),
        })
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
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub fn take_session_token(mut control: SessionControl, mut error: ResMut<SignInError>) {
    let Some(returning) = control.driver.returning.as_mut() else {
        return;
    };
    let returned = match returning.try_take() {
        Ok(None) => return,
        Ok(Some(returned)) => returned,
        Err(Canceled) => {
            // Only a runtime shutting down drops the call; the token went with it.
            tracing::error!(
                kind = returning.kind(),
                "a session call was dropped with the token"
            );
            control.driver.returning = None;
            control.driver.sso_running = false;
            return;
        }
    };
    let driver = &mut *control.driver;
    driver.returning = None;
    let slot = match returned {
        Returned::SignIn(result) => match result {
            Ok(session) => SessionSlot::SignedIn(session),
            Err(failed) => SessionSlot::SignedOut(failed.session),
        },
        Returned::Sso(result) => {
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
        }
        Returned::Restore { asked, slot } => {
            // Finding nothing saved is the normal first launch; only a restore the user asked
            // for says so.
            let nothing_saved = matches!(slot, SessionSlot::SignedOut(_))
                && control.client.1.session().snapshot().state == SessionState::SignedOut;
            if asked && nothing_saved {
                error.0 = Some(SessionFailure::NoSavedSession);
            }
            slot
        }
        Returned::SignedOut(session) => SessionSlot::SignedOut(session),
    };
    control.driver.slot = Some(slot);
    if let Some(request) = control.driver.pending.take() {
        control.dispatch(request);
    }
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
        let returning = match request {
            Request::Password(request) => Returning::SignIn(
                self.bridge
                    .request(self.client.1.sign_in_password(session, request)),
            ),
            Request::Sso(request) => {
                self.driver.sso_running = true;
                Returning::Sso(
                    self.bridge
                        .request(self.client.1.sign_in_sso(session, request)),
                )
            }
            Request::Restore { asked } => Returning::Restore {
                asked,
                reply: self.bridge.request(self.client.1.restore(session)),
            },
        };
        self.driver.returning = Some(returning);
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
    shown: Res<SessionShown>,
    mut driver: ResMut<SessionDriver>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    if requests.read().count() == 0 || !shown.is_signed_in() {
        return;
    }
    let Some(session) = driver.take_signed_in() else {
        return;
    };
    driver.returning = Some(Returning::SignOut(
        bridge.request(client.1.sign_out(session)),
    ));
}

/// The homeserver ended the session: show the sign-in panel with the reason instead of
/// leaving a signed-in screen whose every request fails.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub fn poll_session_ended(
    shown: Res<SessionShown>,
    mut driver: ResMut<SessionDriver>,
    client: Res<ClientHandle>,
    bridge: Res<AsyncBridge>,
) {
    if !shown.is_signed_in() {
        return;
    }
    let Some(session) = driver.take_signed_in() else {
        return;
    };
    match client.1.poll_session_ended(session) {
        SessionPoll::Active(session) => driver.slot = Some(SessionSlot::SignedIn(session)),
        SessionPoll::Ended(cleanup) => {
            driver.returning = Some(Returning::Ended(bridge.request(cleanup)));
        }
    }
}

/// Copy the core's session view-model into [`SessionShown`] and [`SignInError`] when it changed,
/// and do what each change brings: load the rooms on signing in, empty the signed-in screens
/// on leaving.
// Bevy systems take their parameters by value.
#[allow(clippy::needless_pass_by_value)]
pub fn mirror_session(
    client: Res<ClientHandle>,
    mut driver: ResMut<SessionDriver>,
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
    // A signed-in view without its user is not shown; the next version will carry it.
    if matches!(vm.state, SessionState::SignedIn) && vm.user.is_none() {
        return;
    }
    match &vm.state {
        SessionState::SignedIn => error.0 = None,
        SessionState::Failed(SessionFailure::Cancelled) => {}
        SessionState::Failed(failure) => error.0 = Some(failure.clone()),
        _ => {}
    }
    let was_signed_in = shown.is_signed_in();
    let was_in_session = was_signed_in || matches!(shown.vm().state, SessionState::SigningOut);
    match &vm.state {
        SessionState::SignedIn if !was_signed_in => {
            loads.write(LoadRoomList);
        }
        SessionState::SignedOut | SessionState::Failed(_) if was_in_session => {
            commands.queue(forget_signed_in_state);
        }
        _ => {}
    }
    *shown = SessionShown((*vm).clone());
}

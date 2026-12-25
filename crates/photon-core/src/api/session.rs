//! [`SessionApi`](photon_api) for [`Core`].

use crate::Core;
use crate::client_port::SessionPort;
use futures_util::future::AbortHandle;
use futures_util::future::Abortable;
use photon_api::Observable;
use photon_api::session::BoxFuture;
use photon_api::session::PasswordSignIn;
use photon_api::session::Session;
use photon_api::session::SessionApi;
use photon_api::session::SessionPoll;
use photon_api::session::SessionSlot;
use photon_api::session::SessionState;
use photon_api::session::SessionVm;
use photon_api::session::SignInFailed;
use photon_api::session::SignOutStep;
use photon_api::session::SignOutVm;
use photon_api::session::SignedIn;
use photon_api::session::SignedOut;
use photon_api::session::SignedOutAgain;
use photon_api::session::SsoSignIn;
use std::sync::Arc;
use std::time::Duration;
use tracing::Instrument;

impl<P> Core<P> {
    /// Put away all that is on show or in memory of the signed-in account. What is on disk of
    /// it stays.
    pub(crate) fn let_go_of_account(&self) {
        self.forget_drafts();
        self.keys.forget();
        self.identity_reset.close();
        self.key_check.forget();
        self.leave.clear();
        self.media.voice.stop();
        self.media.recorder.discard();
        self.link_previews.clear();
        self.report.close();
        self.moderation.close();
        self.ignore.clear();
        self.space_rooms.close();
        self.invite_block.clear();
        self.people.forget();
        self.thread_list.close();
        self.pins.close();
        self.forward.close();
        self.text_file.close();
        self.join.close();
        self.room_files.close();
        self.room_info.close();
        self.edits.close();
        self.mark_all_read.clear();
        self.source.close();
        self.account_notify.clear();
        self.room_menu.close();
        self.explore.close();
        self.saved.clear();
        self.export.close();
        self.search.clear();
        self.link_device.close();
        self.sessions.close();
        self.new_sessions.clear();
        self.forget_presence();
        // Signing out ends sync: the banner goes now, and a planned restart does nothing.
        self.sync.reset();
        self.reacted.clear();
        self.removed.clear();
        // No room is open once signed out, so no room's call is watched.
        self.calls.follow_room(None);
        self.ringing.clear();
        self.cut_off.forget();
        self.call_log.set_aside();
        self.ringing.offer_cut_off(None);
        self.outgoing.over();
        drop(self.device_check.close());
    }
}

impl<P: SessionPort> Core<P> {
    /// Whether no account but the one in use is signed in on this device.
    fn is_last_account(&self) -> bool {
        self.port.saved_accounts().iter().all(|saved| saved.in_use)
    }

    /// The account leaves this device: what is kept of it here goes too.
    fn forget_account(&self) {
        // Kept by room, of whichever account: with another one signed in, it may be that one's.
        if self.is_last_account() {
            crate::room_alerts::forget(&self.settings);
            self.events.snoozer().forget_rooms();
        }
        self.call_log.forget();
        self.let_go_of_account();
    }
}

impl<P: SessionPort> SessionApi for Core<P> {
    fn session(&self) -> &Observable<SessionVm> {
        self.session.vm()
    }

    fn restore(&self, session: Session<SignedOut>) -> BoxFuture<SessionSlot> {
        let shared = Arc::clone(&self.session);
        let signing = session.begin();
        shared.show(SessionState::SigningIn, None);
        let attempt = self.port.restore_session();
        Box::pin(
            async move { shared.restored(signing, attempt.await) }
                .instrument(tracing::info_span!("session.restore")),
        )
    }

    fn sign_in_password(
        &self,
        session: Session<SignedOut>,
        request: PasswordSignIn,
    ) -> BoxFuture<Result<Session<SignedIn>, SignInFailed>> {
        let shared = Arc::clone(&self.session);
        let signing = session.begin();
        shared.show(SessionState::SigningIn, None);
        let attempt = self.port.sign_in_password(request);
        Box::pin(
            async move { shared.sign_in_finished(signing, attempt.await, "Signing in") }
                .instrument(tracing::info_span!("session.sign_in_password")),
        )
    }

    fn sign_in_sso(
        &self,
        session: Session<SignedOut>,
        request: SsoSignIn,
    ) -> BoxFuture<Result<Session<SignedIn>, SignInFailed>> {
        let shared = Arc::clone(&self.session);
        let signing = session.begin();
        shared.show(SessionState::SigningIn, None);
        let (handle, registration) = AbortHandle::new_pair();
        let id = shared.register_sso(handle);
        let attempt = Abortable::new(self.port.sign_in_sso(request), registration);
        Box::pin(
            async move {
                let result = attempt.await;
                shared.finish_sso(id);
                match result {
                    Ok(result) => {
                        shared.sign_in_finished(signing, result, "Signing in with single sign-on")
                    }
                    Err(_) => Err(shared.cancelled(signing)),
                }
            }
            .instrument(tracing::info_span!("session.sign_in_sso")),
        )
    }

    fn cancel_sign_in(&self) {
        self.session.cancel_sso();
        self.phone_sign_in.end();
    }

    fn replace_sign_in(&self) {
        self.session.replace_sso();
        if self.phone_sign_in.end() {
            self.session.make_way();
        }
    }

    fn sign_out(&self, session: Session<SignedIn>) -> BoxFuture<SignedOutAgain> {
        let shared = Arc::clone(&self.session);
        let rooms = Arc::clone(&self.rooms);
<<<<<<< ours
        self.forget_drafts();
        self.keys.forget();
        self.identity_reset.close();
        self.key_check.forget();
        self.leave.clear();
        self.media.stop_playing();
        self.media.recorder.discard();
        self.link_previews.clear();
        self.report.close();
        self.moderation.close();
        self.ignore.clear();
        self.space_rooms.close();
        self.invite_block.clear();
        self.people.forget();
        self.thread_list.close();
        self.pins.close();
        self.forward.close();
        self.text_file.close();
        self.join.close();
        self.room_files.close();
        self.room_info.close();
        self.edits.close();
        self.mark_all_read.clear();
        self.source.close();
        self.account_notify.clear();
        self.events.snoozer().forget_rooms();
        crate::room_alerts::forget(&self.settings);
        self.room_menu.close();
        self.explore.close();
        self.saved.clear();
        self.export.close();
        self.search.clear();
        self.link_device.close();
        self.sessions.close();
        self.new_sessions.clear();
||||||| base
        self.forget_drafts();
        self.keys.forget();
        self.identity_reset.close();
        self.key_check.forget();
        self.leave.clear();
        self.media.voice.stop();
        self.media.recorder.discard();
        self.link_previews.clear();
        self.report.close();
        self.moderation.close();
        self.ignore.clear();
        self.space_rooms.close();
        self.invite_block.clear();
        self.people.forget();
        self.thread_list.close();
        self.pins.close();
        self.forward.close();
        self.text_file.close();
        self.join.close();
        self.room_files.close();
        self.room_info.close();
        self.edits.close();
        self.mark_all_read.clear();
        self.source.close();
        self.account_notify.clear();
        self.events.snoozer().forget_rooms();
        crate::room_alerts::forget(&self.settings);
        self.room_menu.close();
        self.explore.close();
        self.saved.clear();
        self.export.close();
        self.search.clear();
        self.link_device.close();
        self.sessions.close();
        self.new_sessions.clear();
=======
>>>>>>> theirs
        // Before the account is let go: its status goes first.
        let sign_out = self.playing.sign_out();
        // With another account on this computer the lock stays, or a forgotten PIN would open it.
        let lock = self
            .is_last_account()
            .then(|| Arc::clone(self.events.lock()));
        self.forget_account();
        shared.show(SessionState::SigningOut, None);
        let attempt = sign_out.unwrap_or_else(|| self.port.sign_out());
        Box::pin(
            async move {
                let result = attempt.await;
                rooms.clear();
                let ended = shared.signed_out(session, result);
                // Last: until here the window still holds what the lock keeps from view.
                if let Some(lock) = lock {
                    lock.forget().await;
                }
                ended
            }
            .instrument(tracing::info_span!("session.sign_out")),
        )
    }

    fn poll_session_ended(&self, session: Session<SignedIn>) -> SessionPoll {
        match self.port.poll_session_ended() {
            None => SessionPoll::Active(session),
            Some(cleanup) => {
                tracing::warn!("session ended by the homeserver; signed out");
                self.session.ended();
                let unlock = self.is_last_account().then(|| self.events.lock().forget());
                self.rooms.clear();
<<<<<<< ours
                self.forget_drafts();
                self.keys.forget();
                self.identity_reset.close();
                self.key_check.forget();
                self.leave.clear();
                self.media.stop_playing();
                self.media.recorder.discard();
                self.link_previews.clear();
                self.report.close();
                self.moderation.close();
                self.ignore.clear();
                self.space_rooms.close();
                self.invite_block.clear();
                self.people.forget();
                self.thread_list.close();
                self.pins.close();
                self.forward.close();
                self.text_file.close();
                self.join.close();
                self.room_files.close();
                self.room_info.close();
                self.edits.close();
                self.mark_all_read.clear();
                self.source.close();
                self.account_notify.clear();
        self.events.snoozer().forget_rooms();
        crate::room_alerts::forget(&self.settings);
                self.room_menu.close();
                self.explore.close();
                self.saved.clear();
                self.export.close();
                self.search.clear();
                self.link_device.close();
                self.sessions.close();
                self.new_sessions.clear();
                self.calls.follow_room(None);
                self.ringing.clear();
                self.cut_off.forget();
                self.call_log.forget();
                self.ringing.offer_cut_off(None);
                self.outgoing.over();
                drop(self.device_check.close());
                self.forget_presence();
                self.sync.reset();
                self.reacted.clear();
                self.removed.clear();
||||||| base
                self.forget_drafts();
                self.keys.forget();
                self.identity_reset.close();
                self.key_check.forget();
                self.leave.clear();
                self.media.voice.stop();
                self.media.recorder.discard();
                self.link_previews.clear();
                self.report.close();
                self.moderation.close();
                self.ignore.clear();
                self.space_rooms.close();
                self.invite_block.clear();
                self.people.forget();
                self.thread_list.close();
                self.pins.close();
                self.forward.close();
                self.text_file.close();
                self.join.close();
                self.room_files.close();
                self.room_info.close();
                self.edits.close();
                self.mark_all_read.clear();
                self.source.close();
                self.account_notify.clear();
        self.events.snoozer().forget_rooms();
        crate::room_alerts::forget(&self.settings);
                self.room_menu.close();
                self.explore.close();
                self.saved.clear();
                self.export.close();
                self.search.clear();
                self.link_device.close();
                self.sessions.close();
                self.new_sessions.clear();
                self.calls.follow_room(None);
                self.ringing.clear();
                self.cut_off.forget();
                self.call_log.forget();
                self.ringing.offer_cut_off(None);
                self.outgoing.over();
                drop(self.device_check.close());
                self.forget_presence();
                self.sync.reset();
                self.reacted.clear();
                self.removed.clear();
=======
                self.forget_account();
>>>>>>> theirs
                SessionPoll::Ended(Box::pin(
                    async move {
                        cleanup.await;
                        if let Some(unlock) = unlock {
                            unlock.await;
                        }
                        session.left()
                    }
                    .instrument(tracing::info_span!("session.end")),
                ))
            }
        }
    }

    fn sign_out_card(&self) -> &Observable<Option<SignOutVm>> {
        self.sign_out.vm()
    }

    fn ask_sign_out(&self) {
        self.sign_out.open();
    }

    fn keep_session(&self) {
        self.sign_out.keep();
    }

    fn confirm_sign_out(&self, now: Duration) -> SignOutStep {
        self.sign_out.confirm(now, &self.calls.vm().snapshot())
    }

    fn poll_sign_out(&self, now: Duration) -> SignOutStep {
        self.sign_out.poll(now, &self.calls.vm().snapshot())
    }
}

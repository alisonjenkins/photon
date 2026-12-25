//! The sign-out card's flow: asking, keeping the session, and doing each step the core's
//! sign-out says, a held call left first.

use std::time::Duration;

use iced::Task;
use photon_api::PhotonCore;
use photon_api::session::SignOutStage;
use photon_api::session::SignOutStep;
use photon_api::session::SignedOutAgain;

use super::Handoff;
use super::Held;
use super::Message;
use super::Shell;
use super::elapsed;
use crate::sign_out::SignOutMsg;

/// What a sign-out waiting on a call to end last heard from the core.
#[derive(Debug, Default)]
pub(super) struct SignOutWait {
    /// The call version the core was last asked about.
    call: Option<u64>,
    /// How long the core said to wait for the call to end, while it waits.
    pub(super) wait: Option<Duration>,
}

impl<C: PhotonCore> Shell<C> {
    /// Open, close, confirm or wake the sign-out card.
    pub(super) fn sign_out(&mut self, message: SignOutMsg) -> Task<Message> {
        let task = match message {
            SignOutMsg::Toggle if self.gui.sign_out.is_open() => {
                return self.sign_out(SignOutMsg::Keep);
            }
            SignOutMsg::Toggle => {
                if matches!(self.session, Held::SignedIn(_)) && !self.gui.has_card() {
                    tracing::info!("asking before signing out");
                    self.core.ask_sign_out();
                }
                Task::none()
            }
            SignOutMsg::Keep => {
                tracing::info!("keeping the session");
                self.core.keep_session();
                Task::none()
            }
            SignOutMsg::Confirm => {
                let step = self.core.confirm_sign_out(elapsed());
                self.sign_out_step(step)
            }
            SignOutMsg::Deadline => {
                self.sign_out.wait = None;
                self.poll_sign_out()
            }
        };
        self.refresh();
        task
    }

    /// Ask the core what to do next while the call ends, when the call changed since it was
    /// last asked: the core publishes the call it left, so this needs no tick.
    pub(super) fn follow_sign_out(&mut self) -> Task<Message> {
        if self.gui.sign_out.stage() != Some(SignOutStage::LeavingCall)
            || self.sign_out.call == Some(self.core.call().version())
        {
            return Task::none();
        }
        let task = self.poll_sign_out();
        self.refresh();
        task
    }

    fn poll_sign_out(&mut self) -> Task<Message> {
        self.sign_out.call = Some(self.core.call().version());
        let step = self.core.poll_sign_out(elapsed());
        self.sign_out_step(step)
    }

    /// Do what the core's flow says.
    fn sign_out_step(&mut self, step: SignOutStep) -> Task<Message> {
        match step {
            SignOutStep::Idle => {
                self.sign_out.wait = None;
                Task::none()
            }
            // Leave, then ask again for how long to wait for it.
            SignOutStep::LeaveCall => {
                let leave = self.leave_call();
                Task::batch([leave, self.poll_sign_out()])
            }
            // Sign out on time even if the call never answers: the subscription wakes at
            // the deadline. Keep the first wait, so the timer is not restarted on each look.
            SignOutStep::Wait(remaining) => {
                if self.sign_out.wait.is_none() {
                    self.sign_out.wait = Some(remaining);
                }
                Task::none()
            }
            SignOutStep::SignOut => {
                self.sign_out.wait = None;
                let Held::SignedIn(session) = std::mem::replace(&mut self.session, Held::Lent)
                else {
                    tracing::warn!("sign-out ignored: no signed-in session is held");
                    return Task::none();
                };
                tracing::info!("signing out");
                let ended = Task::perform(self.core.sign_out(session), |ended| {
                    Message::SignedOut(Handoff::new(ended))
                });
                Task::batch([self.put_room_away(), ended])
            }
        }
    }

    /// Hold the signed-out session a sign-out ended with.
    pub(super) fn signed_out(&mut self, result: &Handoff<SignedOutAgain>) -> Task<Message> {
        if let Some(SignedOutAgain { session, failure }) = result.take() {
            if let Some(failure) = failure {
                tracing::warn!(%failure, "signed out; not everything was cleared");
            } else {
                tracing::info!("signed out");
            }
            self.session = Held::SignedOut(session);
        } else {
            tracing::warn!("a sign-out result was delivered twice");
        }
        self.refresh();
        Task::none()
    }
}

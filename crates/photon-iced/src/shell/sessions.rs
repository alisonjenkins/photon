//! The list of the account's sessions: reading it, and renaming, verifying and signing out.

use iced::Task;
use photon_api::DeviceId;
use photon_api::PhotonCore;
use photon_api::encryption::VerifyWith;

use super::Held;
use super::Message;
use super::Shell;
use crate::encryption::EncryptionRequest;
use crate::sessions::NAME_FIELD;
use crate::sessions::PASSWORD_FIELD;
use crate::sessions::SessionsMsg;

impl<C: PhotonCore> Shell<C> {
    /// Something on the list of sessions, or a call it made that ended.
    pub(super) fn sessions(&mut self, message: SessionsMsg) -> Task<Message> {
        let task = match message {
            SessionsMsg::Open => self.read_sessions(),
            SessionsMsg::Accept(shown) => self.accept_sessions(&shown),
            SessionsMsg::Changed => Task::none(),
            SessionsMsg::Choose(device, chosen) => {
                self.gui.sessions.choose(device, chosen);
                Task::none()
            }
            SessionsMsg::ChooseAll(all) => {
                self.gui.sessions.choose_all(all);
                Task::none()
            }
            SessionsMsg::Close => {
                self.core.close_sessions();
                Task::none()
            }
            SessionsMsg::Rename(device) => {
                self.gui.sessions.rename(device);
                iced::widget::operation::focus(NAME_FIELD)
            }
            SessionsMsg::Name(typed) => {
                self.gui.sessions.set_name(typed);
                Task::none()
            }
            SessionsMsg::SaveName => self.rename_session(),
            SessionsMsg::KeepName => {
                let _ = self.gui.sessions.take_name();
                Task::none()
            }
            SessionsMsg::Verify(device) => self.verify_session(device),
            SessionsMsg::AskEnd(devices) => self.ask_end_session(&devices),
            SessionsMsg::Password(typed) => {
                if let Some(typed) = typed.take() {
                    self.gui.sessions.set_password(typed);
                }
                Task::none()
            }
            SessionsMsg::End => self.end_session(),
            SessionsMsg::Keep => {
                self.core.keep_other_session();
                Task::none()
            }
            SessionsMsg::Ended(page) => self.session_ended(page.as_deref()),
        };
        self.refresh();
        task
    }

    /// Escape: stop the rename or the question first, then close the list.
    pub(super) fn dismiss_sessions(&mut self) -> Task<Message> {
        if self.gui.sessions.take_name().is_some() {
            return Task::none();
        }
        if self.gui.sessions.ending().is_some() {
            return self.sessions(SessionsMsg::Keep);
        }
        self.sessions(SessionsMsg::Close)
    }

    /// Read the list again if it is open: a verification may have changed it.
    pub(super) fn reread_sessions(&mut self) -> Task<Message> {
        if self.gui.sessions.is_open() {
            self.sessions(SessionsMsg::Open)
        } else {
            Task::none()
        }
    }

    fn read_sessions(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            tracing::debug!("sessions ignored: nobody is signed in");
            return Task::none();
        };
        self.gui.sessions.set_page_failed(false);
        Task::perform(self.core.open_sessions(session), |()| {
            Message::Sessions(SessionsMsg::Changed)
        })
    }

    fn accept_sessions(&self, shown: &[DeviceId]) -> Task<Message> {
        if let Held::SignedIn(session) = &self.session {
            self.core.accept_sessions(session, shown);
        }
        Task::none()
    }

    fn rename_session(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let Some((device, name)) = self.gui.sessions.take_name() else {
            return Task::none();
        };
        tracing::info!("renaming a session");
        self.core
            .rename_session(session, &device, &name)
            .map_or_else(Task::none, |rename| {
                Task::perform(rename, |()| Message::Sessions(SessionsMsg::Changed))
            })
    }

    /// Show the encryption panel over the list and start the verification there.
    fn verify_session(&mut self, device: DeviceId) -> Task<Message> {
        let own = self
            .gui
            .sessions
            .row(&device)
            .is_some_and(|row| row.current);
        let with = if own {
            VerifyWith::OwnSessions
        } else {
            VerifyWith::OneSession(device)
        };
        tracing::info!(own, "verifying a session from the list");
        let opened = self.gui.encryption_area().open();
        Task::batch([
            self.encryption_call(opened),
            self.encryption_call(Some(EncryptionRequest::Verify(with))),
        ])
    }

    fn ask_end_session(&self, devices: &[DeviceId]) -> Task<Message> {
        let own = |device| self.gui.sessions.row(device).is_some_and(|row| row.current);
        if devices.iter().all(own) {
            // The sign-out card says what this device loses, and ends a held call first.
            self.core.ask_sign_out();
        } else {
            self.core.ask_end_session(devices);
        }
        Task::none()
    }

    fn end_session(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let password = self.gui.sessions.take_password();
        self.core
            .end_session(session, password)
            .map_or_else(Task::none, |end| {
                tracing::info!("signing other sessions out");
                Task::perform(end, |page| Message::Sessions(SessionsMsg::Ended(page)))
            })
    }

    fn session_ended(&mut self, page: Option<&str>) -> Task<Message> {
        if let Some(page) = page {
            let opened = (self.open_link)(page);
            if let Err(error) = &opened {
                tracing::warn!(%error, "account page not opened");
            }
            self.gui.sessions.set_page_failed(opened.is_err());
        }
        let list = self.core.sessions().snapshot();
        let asks = Option::as_ref(&list)
            .and_then(|list| list.ending.as_ref())
            .is_some_and(|ending| ending.needs_password);
        if asks {
            iced::widget::operation::focus(PASSWORD_FIELD)
        } else {
            Task::none()
        }
    }
}

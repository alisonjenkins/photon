//! Locking Photon with a PIN: the steps of the lock and its card, and what the shell keeps
//! still while it is locked.

use iced::Element;
use iced::Subscription;
use iced::Task;
use photon_api::PhotonCore;
use photon_api::session::SessionState;
use photon_text::tr;

use super::Message;
use super::Shell;
use crate::app_lock::AppLockMsg;
use crate::sign_out::SignOutMsg;

impl<C: PhotonCore> Shell<C> {
    /// Something on the lock or on the card that changes the PIN.
    pub(super) fn app_lock(&mut self, message: AppLockMsg) -> Task<Message> {
        let ended = |()| Message::AppLock(AppLockMsg::Ended);
        let task = match message {
            AppLockMsg::Lock => {
                if !self.core.lock_app() {
                    self.notice = Some(tr!("Set a PIN first: Settings, Privacy."));
                }
                Task::none()
            }
            AppLockMsg::Typed(field, typed) => {
                if let Some(typed) = typed.take() {
                    self.gui.app_lock.set(field, typed);
                }
                Task::none()
            }
            AppLockMsg::Unlock => {
                let pin = self.gui.app_lock.take_pin();
                self.core
                    .unlock_app(pin)
                    .map_or_else(Task::none, |check| Task::perform(check, ended))
            }
            AppLockMsg::Ask(change) => {
                self.core.ask_pin(change);
                Task::none()
            }
            AppLockMsg::Save => self
                .core
                .save_pin(self.gui.app_lock.entry())
                .map_or_else(Task::none, |save| Task::perform(save, ended)),
            AppLockMsg::Close => {
                self.core.close_pin();
                Task::none()
            }
            AppLockMsg::Ended => Task::none(),
            AppLockMsg::Forgot => {
                tracing::info!("asking to sign out of the locked window");
                self.core.ask_sign_out();
                Task::none()
            }
        };
        self.refresh();
        // The read receipts held back go as the window comes back.
        Task::batch([
            task,
            self.follow_app_lock(),
            self.mark_read(),
            self.mark_threads_read(),
        ])
    }

    /// Put the focus in the field for the PIN when one is shown.
    pub(super) fn follow_app_lock(&mut self) -> Task<Message> {
        let covering = self.is_covered();
        self.gui
            .app_lock
            .take_focus(covering)
            .map_or_else(Task::none, |field| {
                iced::widget::operation::focus(field.id())
            })
    }

    /// Whether the lock covers the windows. With nobody signed in there is nothing to cover,
    /// and covering it would keep the user from signing in.
    #[must_use]
    pub fn is_covered(&self) -> bool {
        self.gui.app_lock.is_locked()
            && matches!(
                self.core.session().snapshot().state,
                SessionState::SignedIn | SessionState::SigningOut
            )
    }

    /// What every window shows while Photon is locked.
    pub(super) fn cover(&self) -> Element<'_, Message> {
        self.gui
            .app_lock
            .cover(self.gui.sign_out.card(), self.gui.ringing.is_ringing())
    }

    /// What the shell listens to while Photon is locked: nothing that acts on what is under the
    /// lock, but for the key to talk with, which its user may be holding in a call.
    pub(super) fn covered_subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            Subscription::run(super::core_wakes),
            iced::keyboard::listen().filter_map(super::tab_key),
            iced::event::listen_with(super::window_key),
            self.back_subscription(),
            // Enter on the sign-out card.
            iced::keyboard::listen().filter_map(crate::shortcuts::key_press),
            crate::sign_out::deadline(self.sign_out.wait),
            iced::window::resize_events()
                .with(self.gui.call.windows().main())
                .filter_map(crate::panels::resized),
            iced::window::close_requests().map(Message::CloseRequested),
            iced::window::close_events().map(Message::WindowClosed),
            self.focus_changes(),
            self.reader_subscription(),
            // The keys that lock hold Shift, which is let go of behind the lock.
            iced::keyboard::listen().filter_map(crate::shortcuts::shift_change),
            // What was typed just before the lock is still to be kept, and what waits to be
            // sent later goes at its time.
            self.drafts_due(),
            self.scheduled_due(),
            self.talk_subscription(),
        ])
    }

    /// Escape while Photon is locked closes the sign-out card, and nothing under the lock.
    pub(super) fn escape_covered(&mut self) -> Task<Message> {
        if self.gui.sign_out.is_open() {
            self.sign_out(SignOutMsg::Keep)
        } else {
            self.back_out()
        }
    }
}

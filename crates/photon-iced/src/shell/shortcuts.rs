//! Keyboard shortcuts: a key press matched against the core's keymap, and the message the
//! matched shortcut sends, the same one its button sends.

use iced::Task;
use iced::widget::operation::focus;
use photon_api::PhotonCore;
use photon_api::keymap::Action;
use photon_api::navigation::RoomStep;
use photon_api::navigation::Visit;

use super::Held;
use super::Message;
use super::Shell;
use crate::app_lock::AppLockMsg;
use crate::call_bar::CallBarMsg;
use crate::composer;
use crate::device_picker::DevicePickerMsg;
use crate::dialogs::DialogMsg;
use crate::encryption::EncryptionMsg;
use crate::panels::PanelMsg;
use crate::search::SearchMsg;
use crate::settings::SettingsMsg;
use crate::shortcuts::Pressed;
use crate::shortcuts::SEARCH_FIELD;
use crate::shortcuts::ShortcutsMsg;
use crate::room_menu::RoomMenuMsg;
use crate::sign_out::SignOutMsg;
use crate::switcher::SwitcherMsg;
use crate::watch::WatchMsg;

impl<C: PhotonCore> Shell<C> {
    /// Something on the shortcuts card. Its search field has the keys while it is open, and
    /// the composer gets them back.
    pub(super) fn shortcuts(&mut self, message: ShortcutsMsg) -> Task<Message> {
        self.gui.keymap.update(message);
        if self.gui.keymap.is_open() {
            return focus(SEARCH_FIELD);
        }
        focus(composer::FIELD_ID)
    }

    /// Do what the shortcut `pressed` is bound to. The shortcuts card opens and closes from
    /// anywhere; the other shortcuts act only while signed in with no card open, as their
    /// buttons do.
    pub(super) fn shortcut(&mut self, pressed: Pressed) -> Task<Message> {
        // Enter on the sign-out card says yes, unless a button has focus and took it.
        if pressed.key == photon_api::keymap::Key::Enter
            && pressed.modifiers.is_empty()
            && self.gui.sign_out.is_asking()
            && !self.gui.keymap.is_open()
        {
            return self.sign_out(SignOutMsg::Confirm);
        }
        if self.is_covered() {
            return Task::none();
        }
        if let Some(done) = self.message_key(pressed) {
            return done;
        }
        let Some(action) = crate::shortcuts::action(self.gui.keymap.keymap(), pressed) else {
            return Task::none();
        };
        tracing::debug!(?action, "shortcut");
        if action == Action::ShortcutsHelp {
            return self.shortcuts(ShortcutsMsg::Toggle);
        }
        if action == Action::SignOut {
            return self.sign_out(SignOutMsg::Toggle);
        }
        // With a card open too: it is under the lock then.
        if action == Action::LockApp && matches!(self.session, Held::SignedIn(_)) {
            return self.app_lock(AppLockMsg::Lock);
        }
        if !matches!(self.session, Held::SignedIn(_)) || self.gui.has_card() {
            return Task::none();
        }
        if action == Action::PickMessage {
            return self.pick_message();
        }
        self.shortcut_message(action)
            .map_or_else(Task::none, |message| self.update(message))
    }

    /// The message a shortcut sends, the same one its button sends, or `None` for one this
    /// GUI has no control for yet.
    // Scoped, not crate-wide: a wildcard here would hide a new shortcut from this GUI.
    #[deny(clippy::wildcard_enum_match_arm)]
    const fn shortcut_message(&self, action: Action) -> Option<Message> {
        Some(match action {
            Action::OpenSettings => Message::Settings(SettingsMsg::Toggle),
            Action::CreateRoom => Message::Dialog(DialogMsg::OpenCreateRoom),
            Action::StartChat => Message::Dialog(DialogMsg::OpenStartDm),
            Action::JoinOrLeaveCall => Message::CallBar(if self.joined.is_some() {
                CallBarMsg::Leave
            } else {
                CallBarMsg::Join
            }),
            Action::ToggleMicrophone => Message::CallBar(CallBarMsg::ToggleMicrophone),
            Action::ToggleDeafen => Message::CallBar(CallBarMsg::ToggleDeafen),
            Action::ToggleCamera => Message::CallBar(CallBarMsg::ToggleCamera),
            Action::ToggleScreenShare => Message::CallBar(CallBarMsg::ToggleShare),
            Action::ToggleShareAudio => Message::CallBar(CallBarMsg::NextShareAudio),
            Action::FollowActiveTab => Message::CallBar(CallBarMsg::ToggleFollowTab),
            Action::DevicePicker => Message::DevicePicker(DevicePickerMsg::Open),
            Action::VerifyDevice | Action::Recovery => Message::Encryption(EncryptionMsg::Toggle),
            Action::ToggleRoomList => Message::Panels(PanelMsg::ToggleRooms),
            Action::ToggleWatchChat => Message::Watch(WatchMsg::ToggleChat),
            Action::QuickSwitcher => Message::Switcher(SwitcherMsg::Open),
            Action::PreviousRoom => Message::StepRoom(RoomStep::Previous),
            Action::NextRoom => Message::StepRoom(RoomStep::Next),
            Action::PreviousUnreadRoom => Message::StepRoom(RoomStep::PreviousUnread),
            Action::NextUnreadRoom => Message::StepRoom(RoomStep::NextUnread),
            Action::NextMention => Message::StepRoom(RoomStep::NextMention),
            Action::PreviousSpace => Message::MoveRail { down: false },
            Action::NextSpace => Message::MoveRail { down: true },
            Action::MarkRoomRead => Message::RoomMenu(RoomMenuMsg::MarkOpenRead),
            Action::RoomBack => Message::VisitRoom(Visit::Back),
            Action::RoomForward => Message::VisitRoom(Visit::Forward),
            Action::SaveDiagnostics => Message::SaveDiagnostics,
            Action::SearchMessages => Message::Search(SearchMsg::Open),
            Action::LockApp => Message::AppLock(AppLockMsg::Lock),
            Action::PickMessage
            | Action::ShortcutsHelp
            | Action::Upload
            | Action::ToggleObsShare => return None,
            Action::SignOut => Message::SignOut(SignOutMsg::Toggle),
        })
    }
}

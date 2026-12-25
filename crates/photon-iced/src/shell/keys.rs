//! Changing the recovery key, and exporting and importing the room keys, from the encryption panel.

use iced::Task;
use photon_api::PhotonCore;
use photon_text::tr;

use super::Handoff;
use super::Held;
use super::Message;
use super::Shell;
use crate::attach::Found;
use crate::encryption::EncryptionMsg;
use crate::keys::KeysMsg;
use crate::keys::PASSPHRASE_FIELD;

impl<C: PhotonCore> Shell<C> {
    /// Something on the part of the encryption panel that looks after the keys.
    pub(super) fn keys(&mut self, message: KeysMsg) -> Task<Message> {
        let task = match message {
            KeysMsg::AskChange => {
                self.core.clear_keys_notice();
                self.gui.keys.ask_change();
                iced::widget::operation::focus(PASSPHRASE_FIELD)
            }
            KeysMsg::AskExport => {
                self.core.clear_keys_notice();
                self.ask_export();
                iced::widget::operation::focus(PASSPHRASE_FIELD)
            }
            KeysMsg::Passphrase(typed) => {
                if let Some(typed) = typed.take() {
                    self.gui.keys.set_passphrase(typed);
                }
                Task::none()
            }
            KeysMsg::Again(typed) => {
                if let Some(typed) = typed.take() {
                    self.gui.keys.set_again(typed);
                }
                Task::none()
            }
            KeysMsg::Cancel => {
                self.close_keys_form();
                Task::none()
            }
            KeysMsg::Change => self.change_recovery_key(),
            KeysMsg::ChangeEnded(key) => self.recovery_key_changed(&key),
            KeysMsg::OnlyRoom(only) => {
                self.gui.keys.set_only_room(only);
                Task::none()
            }
            KeysMsg::Export => self.export_room_keys(),
            KeysMsg::ExportEnded => Task::none(),
            KeysMsg::AskImport => self.choose_keys(),
            KeysMsg::ImportChosen(chosen) => self.keys_chosen(chosen),
            KeysMsg::Import => self.import_room_keys(),
            KeysMsg::ImportEnded => {
                self.keys_imported();
                Task::none()
            }
        };
        self.refresh();
        task
    }

    /// Close the form and wipe what was typed.
    pub(super) fn close_keys_form(&mut self) {
        self.gui.keys.close();
        self.core.clear_keys_notice();
    }

    fn change_recovery_key(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let passphrase = self.gui.keys.take_optional();
        self.core
            .change_recovery_key(session, passphrase)
            .map_or_else(Task::none, |change| {
                Task::perform(change, |key| {
                    Message::Keys(KeysMsg::ChangeEnded(Handoff::new(key)))
                })
            })
    }

    /// Show the new key. It is the only copy, so the panel opens again if it was closed.
    fn recovery_key_changed(
        &mut self,
        key: &Handoff<Option<photon_api::encryption::RecoveryKey>>,
    ) -> Task<Message> {
        let Some(Some(key)) = key.take() else {
            return Task::none();
        };
        if !matches!(self.session, Held::SignedIn(_)) {
            return Task::none();
        }
        self.gui.keys.close();
        let opened = if self.gui.encryption_area().is_open() {
            None
        } else {
            self.gui.encryption_area().open()
        };
        let shown = EncryptionMsg::SetUpFinished(Handoff::new(Some(key)));
        let _ = self.gui.encryption_area().update(shown);
        self.encryption_call(opened)
    }

    fn choose_keys(&mut self) -> Task<Message> {
        self.core.clear_keys_notice();
        self.attachments
            .choose_many()
            .map_or_else(Task::none, |choose| {
                tracing::info!("choosing a file of room keys");
                Task::perform(choose, |chosen| {
                    Message::Keys(KeysMsg::ImportChosen(chosen))
                })
            })
    }

    fn keys_chosen(&mut self, chosen: Found) -> Task<Message> {
        self.attachments.choose_ended();
        let files = chosen.unwrap_or_else(|error| {
            tracing::warn!(%error, "the file chooser did not open");
            self.notice = Some(tr!("The file chooser could not be opened."));
            Vec::new()
        });
        // None when the user changed their mind.
        let Some(file) = files.into_iter().next() else {
            return Task::none();
        };
        if !self.gui.encryption_area().is_open() {
            return Task::none();
        }
        self.gui.keys.ask_import(file);
        iced::widget::operation::focus(PASSPHRASE_FIELD)
    }

    fn import_room_keys(&self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let (file, passphrase) = self.gui.keys.import();
        self.core
            .import_room_keys(session, file.to_owned(), passphrase)
            .map_or_else(Task::none, |import| {
                Task::perform(import, |()| Message::Keys(KeysMsg::ImportEnded))
            })
    }

    /// Close the form once its file is read. After a failure it stays, to try again.
    fn keys_imported(&mut self) {
        let vm = self.core.keys().snapshot();
        let done = vm.notice.as_ref().is_some_and(|notice| !notice.is_failure());
        if done && self.gui.keys.imports() {
            self.gui.keys.close();
        }
    }

    /// Open the form that exports the room keys, which offers the open room alone.
    fn ask_export(&mut self) {
        let rooms = self.core.room_list().snapshot();
        let open = self.gui.open_room_id().and_then(|open| {
            let row = rooms.iter().find(|row| row.id == *open)?;
            Some((row.id.clone(), row.name.as_ref()))
        });
        self.gui.keys.ask_export(open);
    }

    fn export_room_keys(&mut self) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let (passphrase, again) = self.gui.keys.both();
        let export = self
            .core
            .export_room_keys(session, passphrase, again, self.gui.keys.only());
        export.map_or_else(Task::none, |export| {
            self.gui.keys.close();
            Task::perform(export, |()| Message::Keys(KeysMsg::ExportEnded))
        })
    }
}

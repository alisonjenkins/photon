//! The part of the encryption panel that looks after the keys (parity row A3): change the
//! recovery key, and export the room keys to a file.
//!
//! Each starts as a button that opens a small form, because a new recovery key stops the old
//! one working. What is typed is a `RecoveryKey`, so it is wiped when dropped.

use iced::Element;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::Row;
use iced::widget::text;
use iced::widget::text_input;
use photon_api::encryption::RecoveryKey;
use photon_api::keys::KeysVm;

use crate::focusable_button::focusable_button;
use crate::shell::Handoff;
use crate::shell::Message;

pub const ASK_CHANGE: &str = "Change recovery key…";
pub const CHANGE: &str = "Change it";
pub const ASK_EXPORT: &str = "Export room keys…";
pub const EXPORT: &str = "Export";
pub const CANCEL: &str = "Cancel";

const CHANGE_LINE: &str = "You get a new recovery key to write down, and the old one stops working. Your sessions stay signed in.";
const EXPORT_LINE: &str = "Saves the keys to your encrypted messages in a file that Element and other Matrix apps can import. Anyone with the file and its passphrase can read those messages.";

/// The passphrase field that is focused when a form opens.
pub const PASSPHRASE_FIELD: &str = "keys.passphrase";

/// What this part of the panel reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeysMsg {
    /// Open the form that changes the recovery key.
    AskChange,
    Change,
    /// The change ended, with the only copy of the new key if it worked.
    ChangeEnded(Handoff<Option<RecoveryKey>>),
    /// Open the form that exports the room keys.
    AskExport,
    Export,
    ExportEnded,
    /// Typed into the passphrase field.
    Passphrase(Handoff<RecoveryKey>),
    /// Typed into the field that repeats it.
    Again(Handoff<RecoveryKey>),
    /// Close the form.
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Form {
    #[default]
    Closed,
    Change,
    Export,
}

/// This part of the panel as the iced GUI draws it.
#[derive(Debug)]
pub struct KeysArea {
    vm: KeysVm,
    form: Form,
    passphrase: RecoveryKey,
    again: RecoveryKey,
}

impl Default for KeysArea {
    fn default() -> Self {
        Self {
            vm: KeysVm::default(),
            form: Form::Closed,
            passphrase: empty(),
            again: empty(),
        }
    }
}

fn empty() -> RecoveryKey {
    RecoveryKey::new(String::new())
}

impl KeysArea {
    pub fn show(&mut self, vm: &KeysVm) {
        self.vm.clone_from(vm);
    }

    #[must_use]
    pub fn asks(&self) -> bool {
        self.form != Form::Closed
    }

    pub fn ask_change(&mut self) {
        self.open(Form::Change);
    }

    pub fn ask_export(&mut self) {
        self.open(Form::Export);
    }

    pub fn close(&mut self) {
        self.open(Form::Closed);
    }

    fn open(&mut self, form: Form) {
        self.form = form;
        self.passphrase = empty();
        self.again = empty();
    }

    pub fn set_passphrase(&mut self, typed: RecoveryKey) {
        self.passphrase = typed;
    }

    pub fn set_again(&mut self, typed: RecoveryKey) {
        self.again = typed;
    }

    /// The passphrase for a new recovery key, if one was typed.
    pub fn take_optional(&mut self) -> Option<RecoveryKey> {
        let typed = std::mem::replace(&mut self.passphrase, empty());
        (!typed.expose().trim().is_empty()).then_some(typed)
    }

    /// The two passphrases for an export. They stay typed, so a slip can be corrected.
    #[must_use]
    pub fn both(&self) -> (RecoveryKey, &RecoveryKey) {
        let passphrase = RecoveryKey::new(self.passphrase.expose().to_owned());
        (passphrase, &self.again)
    }

    /// The buttons, or the open form. `can_change` when this session has a recovery key.
    #[must_use]
    pub fn view(&self, can_change: bool) -> Element<'_, Message> {
        let mut part = Column::new().spacing(6);
        match self.form {
            Form::Closed => {}
            Form::Change => {
                part = part
                    .push(text(CHANGE_LINE).boxed())
                    .push(self.field("Passphrase (optional)", KeysMsg::Change));
            }
            Form::Export => {
                part = part
                    .push(text(EXPORT_LINE).boxed())
                    .push(self.field("Passphrase for the file", KeysMsg::Export))
                    .push(
                        text_input("The passphrase again", self.again.expose())
                            .secure(true)
                            .on_input(|typed| keys(KeysMsg::Again(secret(typed))))
                            .on_submit(keys(KeysMsg::Export))
                            .boxed(),
                    );
            }
        }
        if let Some(busy) = self.vm.busy {
            return part.push(text(busy.to_string()).boxed()).boxed();
        }
        if let Some(notice) = &self.vm.notice {
            part = part.push(text(notice.to_string()).boxed());
        }
        let buttons: &[(&str, KeysMsg)] = match self.form {
            Form::Closed if can_change => &[
                (ASK_CHANGE, KeysMsg::AskChange),
                (ASK_EXPORT, KeysMsg::AskExport),
            ],
            Form::Closed => &[(ASK_EXPORT, KeysMsg::AskExport)],
            Form::Change => &[(CANCEL, KeysMsg::Cancel), (CHANGE, KeysMsg::Change)],
            Form::Export => &[(CANCEL, KeysMsg::Cancel), (EXPORT, KeysMsg::Export)],
        };
        let row = buttons
            .iter()
            .fold(Row::new().spacing(8), |row, (label, message)| {
                row.push(focusable_button(text(*label), keys(message.clone())))
            });
        part.push(row.boxed()).boxed()
    }

    fn field(&self, placeholder: &'static str, submit: KeysMsg) -> Element<'_, Message> {
        text_input(placeholder, self.passphrase.expose())
            .id(PASSPHRASE_FIELD)
            .secure(true)
            .on_input(|typed| keys(KeysMsg::Passphrase(secret(typed))))
            .on_submit(keys(submit))
            .boxed()
    }
}

fn secret(typed: String) -> Handoff<RecoveryKey> {
    Handoff::new(RecoveryKey::new(typed))
}

const fn keys(message: KeysMsg) -> Message {
    Message::Keys(message)
}

//! The part of the encryption panel that looks after the keys (parity row A3): change the
//! recovery key, export the room keys to a file, and import such a file.
//!
//! Each starts as a button that opens a small form, because a new recovery key stops the old
//! one working. What is typed is a `RecoveryKey`, so it is wiped when dropped.

use std::path::Path;
use std::path::PathBuf;

use iced::Element;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::Row;
use iced::widget::text;
use iced::widget::text_input;
use photon_api::RoomId;
use photon_api::encryption::RecoveryKey;
use photon_api::keys::KeysVm;
use photon_text::tr;

use crate::attach::Found;
use crate::focusable_button::focusable_button;
use crate::shell::Handoff;
use crate::shell::Message;

pub const ASK_CHANGE: &str = "Change recovery key…";
pub const CHANGE: &str = "Change it";
pub const ASK_EXPORT: &str = "Export room keys…";
pub const EXPORT: &str = "Export";
pub const ASK_IMPORT: &str = "Import room keys…";
pub const IMPORT: &str = "Import";
/// The button in the export form that leaves the other rooms out, and the one that takes them in.
pub const ALL_ROOMS: &str = "The keys of all rooms instead";
pub const CANCEL: &str = "Cancel";

const CHANGE_LINE: &str = "You get a new recovery key to write down, and the old one stops working. Your sessions stay signed in.";
const EXPORT_LINE: &str = "Saves the keys to your encrypted messages in a file that Element and other Matrix apps can import. Anyone with the file and its passphrase can read those messages.";

const IMPORT_LINE: &str = "Reads the keys to your encrypted messages from a file that Element, another Matrix app or Photon saved. Import only a file of your own.";

/// How much of a room's name is shown.
const NAME_CHARS: usize = 40;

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
    /// Export only the keys of the room the form offers, or those of all rooms.
    OnlyRoom(bool),
    Export,
    ExportEnded,
    /// Choose the file to import.
    AskImport,
    /// The file chooser closed.
    ImportChosen(Found),
    Import,
    ImportEnded,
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
    Import,
}

/// This part of the panel as the iced GUI draws it.
#[derive(Debug)]
pub struct KeysArea {
    vm: KeysVm,
    form: Form,
    passphrase: RecoveryKey,
    again: RecoveryKey,
    /// The file to import.
    file: PathBuf,
    /// The room that was open when the export form was, and its name.
    room: Option<(RoomId, String)>,
    /// Export the keys of that room alone.
    only_room: bool,
}

impl Default for KeysArea {
    fn default() -> Self {
        Self {
            vm: KeysVm::default(),
            form: Form::Closed,
            passphrase: empty(),
            again: empty(),
            file: PathBuf::new(),
            room: None,
            only_room: false,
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

    /// Open the export form, which offers to export `room` alone, the open room and its name.
    pub fn ask_export(&mut self, room: Option<(RoomId, &str)>) {
        self.open(Form::Export);
        self.room = room.map(|(id, name)| (id, short(name)));
    }

    pub const fn set_only_room(&mut self, only: bool) {
        self.only_room = only;
    }

    /// The one room to export the keys of; `None` for all rooms.
    #[must_use]
    pub fn only(&self) -> Option<&RoomId> {
        let (room, _) = self.room.as_ref()?;
        self.only_room.then_some(room)
    }

    /// Ask for the passphrase of `file`, to import it.
    pub fn ask_import(&mut self, file: PathBuf) {
        self.open(Form::Import);
        self.file = file;
    }

    /// The file to import and its passphrase, which stays typed so a slip can be corrected.
    #[must_use]
    pub fn import(&self) -> (&Path, RecoveryKey) {
        (
            &self.file,
            RecoveryKey::new(self.passphrase.expose().to_owned()),
        )
    }

    /// Whether the form that imports a file is open.
    #[must_use]
    pub fn imports(&self) -> bool {
        self.form == Form::Import
    }

    pub fn close(&mut self) {
        self.open(Form::Closed);
    }

    fn open(&mut self, form: Form) {
        self.form = form;
        self.passphrase = empty();
        self.again = empty();
        self.room = None;
        self.only_room = false;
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
                    .push(text(tr(CHANGE_LINE)).boxed())
                    .push(self.field(tr!("Passphrase (optional)"), KeysMsg::Change));
            }
            Form::Export => {
                part = part
                    .push(self.whose())
                    .push(self.field(tr!("Passphrase for the file"), KeysMsg::Export))
                    .push(
                        text_input(tr!("The passphrase again"), self.again.expose())
                            .secure(true)
                            .on_input(|typed| keys(KeysMsg::Again(secret(typed))))
                            .on_submit(keys(KeysMsg::Export))
                            .boxed(),
                    );
            }
            Form::Import => {
                let name = self.file.file_name().unwrap_or_default();
                part = part
                    .push(text(tr(IMPORT_LINE)).boxed())
                    .push(text(tr!("File: {name}", name = name.to_string_lossy())).boxed())
                    .push(self.field(tr!("The passphrase of the file"), KeysMsg::Import));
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
                (tr(ASK_CHANGE), KeysMsg::AskChange),
                (tr(ASK_EXPORT), KeysMsg::AskExport),
                (tr(ASK_IMPORT), KeysMsg::AskImport),
            ],
            Form::Closed => &[
                (tr(ASK_EXPORT), KeysMsg::AskExport),
                (tr(ASK_IMPORT), KeysMsg::AskImport),
            ],
            Form::Change => &[(tr(CANCEL), KeysMsg::Cancel), (tr(CHANGE), KeysMsg::Change)],
            Form::Export => &[(tr(CANCEL), KeysMsg::Cancel), (tr(EXPORT), KeysMsg::Export)],
            Form::Import => &[(tr(CANCEL), KeysMsg::Cancel), (tr(IMPORT), KeysMsg::Import)],
        };
        let row = buttons
            .iter()
            .fold(Row::new().spacing(8), |row, (label, message)| {
                row.push(focusable_button(text(*label), keys(message.clone())))
            });
        part.push(row.wrap().vertical_spacing(8).boxed()).boxed()
    }

    /// Whose keys the export form saves, and the button that changes that.
    fn whose(&self) -> Element<'_, Message> {
        let line = match &self.room {
            Some((_, name)) if self.only_room => tr!("Saves the keys to the encrypted messages in “{name}” in a file that Element and other Matrix apps can import. Anyone with the file and its passphrase can read those messages.", name = name),
            _ => tr(EXPORT_LINE).to_owned(),
        };
        let part = Column::new().spacing(6).push(text(line).boxed());
        let Some((_, name)) = &self.room else {
            return part.boxed();
        };
        let label = if self.only_room {
            tr(ALL_ROOMS).to_owned()
        } else {
            only_label(name)
        };
        let other = keys(KeysMsg::OnlyRoom(!self.only_room));
        part.push(focusable_button(text(label), other).boxed())
            .boxed()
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

/// The button that exports the keys of the room called `name` alone.
#[must_use]
pub fn only_label(name: &str) -> String {
    tr!("Only the keys of “{name}”", name = name)
}

/// Others chose the name, and a long one would push the buttons out of sight.
fn short(name: &str) -> String {
    let mut chars = name.chars();
    let mut shown: String = chars.by_ref().take(NAME_CHARS).collect();
    if chars.next().is_some() {
        shown.push('…');
    }
    shown
}

fn secret(typed: String) -> Handoff<RecoveryKey> {
    Handoff::new(RecoveryKey::new(typed))
}

const fn keys(message: KeysMsg) -> Message {
    Message::Keys(message)
}

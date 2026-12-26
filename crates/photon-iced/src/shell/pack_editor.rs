//! Making and changing a room's packs of custom emoji and stickers.

use std::path::PathBuf;

use iced::Task;
use photon_api::PhotonCore;
use photon_api::pack_editor::PackFile;
use photon_api::session::BoxFuture;

use super::Held;
use super::Message;
use super::Shell;
use crate::pack_editor::PackEditorMsg;

/// The largest file read. One this large is no picture for a pack, which the core then says.
const MOST_BYTES: u64 = 4 * 1024 * 1024;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn pack_editor(&mut self, message: PackEditorMsg) -> Task<Message> {
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        let mut sent = None;
        match message {
            PackEditorMsg::Open(room) => {
                tracing::info!("opening the packs of emoji of a room");
                sent = Some(self.core.open_room_packs(session, &room));
            }
            PackEditorMsg::Done => {}
            PackEditorMsg::New => self.core.new_pack(),
            PackEditorMsg::Edit(key) => self.core.edit_pack(&key),
            PackEditorMsg::Change(edit) => self.core.change_pack(edit),
            PackEditorMsg::Add => return self.choose_emoji(),
            PackEditorMsg::Chosen(chosen) => {
                self.attachments.choose_ended();
                return match chosen {
                    Ok(paths) if paths.is_empty() => Task::none(),
                    Ok(paths) => Task::perform(read(paths), |files| {
                        Message::PackEditor(PackEditorMsg::Read(files))
                    }),
                    Err(why) => {
                        tracing::warn!(%why, "no pictures chosen for a pack");
                        self.gui.pack_editor.choose_failed(why);
                        Task::none()
                    }
                };
            }
            PackEditorMsg::Read(files) => sent = self.core.add_to_pack(session, files),
            PackEditorMsg::Back => self.core.leave_pack(),
            PackEditorMsg::Save => sent = self.core.save_pack(session),
            PackEditorMsg::Ask(key) => self.gui.pack_editor.ask(key),
            PackEditorMsg::Delete(key) => sent = self.core.delete_pack(session, &key),
            PackEditorMsg::Close => self.core.close_room_packs(),
        }
        self.refresh();
        sent.map_or_else(Task::none, answered)
    }

    /// Escape on the card.
    pub(super) fn escape_packs(&mut self) -> Task<Message> {
        let does = self.gui.pack_editor.escape();
        does.map_or_else(Task::none, |message| self.pack_editor(message))
    }

    fn choose_emoji(&mut self) -> Task<Message> {
        self.attachments
            .choose_many()
            .map_or_else(Task::none, |choose| {
                Task::perform(choose, |chosen| {
                    Message::PackEditor(PackEditorMsg::Chosen(chosen))
                })
            })
    }
}

/// Wait for `sent`, and show what came of it.
fn answered(sent: BoxFuture<()>) -> Task<Message> {
    Task::perform(sent, |()| Message::PackEditor(PackEditorMsg::Done))
}

/// The files at `paths`. One that is too large or cannot be read comes without its bytes.
async fn read(paths: Vec<PathBuf>) -> Vec<PackFile> {
    let mut files = Vec::new();
    for path in paths {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned());
        let small = photon_native::files::find_file(path.clone())
            .await
            .is_ok_and(|found| found.bytes <= MOST_BYTES);
        let bytes = if small {
            photon_native::files::read_file(path)
                .await
                .map(|file| file.bytes)
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        files.push(PackFile {
            name: name.unwrap_or_default(),
            bytes,
        });
    }
    files
}

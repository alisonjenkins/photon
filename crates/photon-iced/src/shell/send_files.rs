//! Files to send: putting them on the card, and sending them one after another.

use std::path::PathBuf;

use iced::Task;
use photon_api::DraftId;
use photon_api::PhotonCore;
use photon_api::timeline::FileToSend;
use photon_native::files::ChosenFile;

use super::Held;
use super::Message;
use super::Shell;
use crate::send_files::Place;
use crate::send_files::ROOM_CHANGED;
use crate::send_files::SendFilesMsg;

impl<C: PhotonCore> Shell<C> {
    pub(super) fn send_files(&mut self, message: SendFilesMsg) -> Task<Message> {
        match message {
            SendFilesMsg::Cancel => {
                self.gui.send_files.close();
                Task::none()
            }
            SendFilesMsg::Caption(caption) => {
                self.gui.send_files.write_caption(caption);
                Task::none()
            }
            SendFilesMsg::Chosen(chosen) => {
                self.attachments.choose_ended();
                self.look_at_files(chosen)
            }
            SendFilesMsg::Found(found) => self.look_at_files(found),
            SendFilesMsg::Dropped(path) => {
                tracing::info!("a file was dropped");
                self.look_at_files(Ok(vec![path]))
            }
            SendFilesMsg::LookedAt(found) => {
                if let Some(place) = self.files_go() {
                    self.gui.send_files.add(place, found);
                }
                Task::none()
            }
            SendFilesMsg::Remove(at) => {
                self.gui.send_files.remove(at);
                Task::none()
            }
            SendFilesMsg::Send => {
                let first = self.gui.send_files.start();
                first.map_or_else(Task::none, read_file)
            }
            SendFilesMsg::Smaller(on) => {
                self.gui.send_files.make_smaller(on);
                Task::none()
            }
            SendFilesMsg::Read(Ok(file)) if self.gui.send_files.shrinks(&file) => {
                self.shrink_file(file)
            }
            SendFilesMsg::Read(Ok(file)) | SendFilesMsg::Shrunk(file) => self.send_read_file(file),
            SendFilesMsg::Sent {
                reply,
                result: Ok(()),
            } => {
                tracing::info!("file sent");
                if let Some((draft, answered)) = reply {
                    self.core.reply_sent(&draft, &answered);
                    self.show_reply_of(&draft);
                }
                let next = self.gui.send_files.sent();
                next.map_or_else(Task::none, read_file)
            }
            SendFilesMsg::Read(Err(why))
            | SendFilesMsg::Sent {
                result: Err(why), ..
            } => {
                tracing::warn!(%why, "file not sent");
                self.gui.send_files.failed(why);
                Task::none()
            }
        }
    }

    /// Where files go now: the open room, or its open thread. `None` where nothing can be
    /// written.
    fn files_go(&mut self) -> Option<Place> {
        if !matches!(self.session, Held::SignedIn(_)) {
            return None;
        }
        self.gui.composer_area().draft()?;
        Some(Place {
            room: self.gui.open_room_id()?.clone(),
            thread: self.gui.timeline_area().thread_root().cloned(),
        })
    }

    /// Find out which of `files` can be sent, to put them on the card.
    fn look_at_files(&mut self, files: Result<Vec<PathBuf>, String>) -> Task<Message> {
        if self.files_go().is_none() {
            tracing::debug!("files ignored: there is no room to send them to");
            return Task::none();
        }
        let files = match files {
            Ok(files) if files.is_empty() => return Task::none(),
            Ok(files) => files,
            Err(why) => {
                tracing::warn!(%why, "no file attached");
                self.gui.composer_area().fail(why);
                return Task::none();
            }
        };
        let look = async move {
            let mut found = Vec::with_capacity(files.len());
            for path in files {
                let file = photon_native::files::find_file(path).await;
                found.push(file.map_err(|error| error.to_string()));
            }
            found
        };
        Task::perform(look, |found| {
            Message::SendFiles(SendFilesMsg::LookedAt(found))
        })
    }

    /// Make the picture just read smaller, and go on.
    fn shrink_file(&self, file: ChosenFile) -> Task<Message> {
        let ChosenFile { filename, bytes } = file;
        Task::perform(
            self.core.smaller_picture(filename, bytes),
            |(filename, bytes)| {
                Message::SendFiles(SendFilesMsg::Shrunk(ChosenFile { filename, bytes }))
            },
        )
    }

    /// Send the file just read where the card said it goes.
    fn send_read_file(&mut self, file: ChosenFile) -> Task<Message> {
        let Some((place, caption)) = self.gui.send_files.next_goes() else {
            return Task::none();
        };
        // The core sends to the open room.
        if self.files_go().is_none_or(|now| now.room != place.room) {
            self.gui.send_files.failed(ROOM_CHANGED.to_owned());
            return Task::none();
        }
        let Held::SignedIn(session) = &self.session else {
            return Task::none();
        };
        tracing::info!(bytes = file.bytes.len(), "sending a file");
        // The first file answers the message the composer's reply names, which ends it, so
        // the files after it are plain ones.
        let reply = match place.thread {
            None => {
                let draft = DraftId::Composer(place.room);
                self.core.reply(&draft).map(|reply| (draft, reply.event))
            }
            Some(_) => None,
        };
        let send = self.core.send_file(
            session,
            FileToSend {
                filename: file.filename,
                bytes: file.bytes,
                caption,
                thread_root: place.thread,
                in_reply_to: reply.as_ref().map(|(_, answered)| answered.clone()),
            },
        );
        Task::perform(send, move |sent| {
            Message::SendFiles(SendFilesMsg::Sent {
                reply,
                result: sent.map_err(|error| error.to_string()),
            })
        })
    }
}

fn read_file(path: PathBuf) -> Task<Message> {
    let read = async move {
        let file = photon_native::files::read_file(path).await;
        file.map_err(|error| error.to_string())
    };
    Task::perform(read, |file| Message::SendFiles(SendFilesMsg::Read(file)))
}

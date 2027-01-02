//! Files to send: putting them on the card, and sending them one after another.

use std::path::PathBuf;

use iced::Subscription;
use iced::Task;
use photon_api::DraftId;
use photon_api::PhotonCore;
use photon_api::timeline::FileToSend;
use photon_native::files::ChosenFile;
use photon_text::tr;

use super::Held;
use super::Message;
use super::Shell;
use crate::send_files;
use crate::send_files::At;
use crate::send_files::Place;
use crate::send_files::ROOM_CHANGED;
use crate::send_files::SendFilesArea;
use crate::send_files::SendFilesMsg;
use crate::send_files::Shrinks;
use crate::thread_window::OwnWindow;

impl<C: PhotonCore> Shell<C> {
    const fn files_at(&mut self, at: At) -> &mut SendFilesArea {
        match at {
            At::Main => &mut self.gui.send_files,
            At::Window(which) => &mut self.gui.own_window(which).files,
        }
    }

    /// Files dropped on a window go where that window shows.
    pub(super) fn dropped_files(&self) -> Subscription<Message> {
        iced::event::listen_with(send_files::dropped)
            .with((self.gui.thread_window.id(), self.gui.room_window.id()))
            .map(|((thread, room), (window, path))| {
                let at = if thread == Some(window) {
                    At::Window(OwnWindow::Thread)
                } else if room == Some(window) {
                    At::Window(OwnWindow::Room)
                } else {
                    At::Main
                };
                at.files(SendFilesMsg::Dropped(path))
            })
    }

    pub(super) fn send_files(&mut self, at: At, message: SendFilesMsg) -> Task<Message> {
        match message {
            SendFilesMsg::Cancel => {
                if self.files_at(at).shrinking.is_some() {
                    self.core.stop_shrinking();
                }
                self.files_at(at).close();
                Task::none()
            }
            SendFilesMsg::Caption(caption) => {
                self.files_at(at).write_caption(caption);
                Task::none()
            }
            SendFilesMsg::Chosen(chosen) => {
                self.attachments.choose_ended();
                self.look_at_files(at, chosen)
            }
            SendFilesMsg::HandOver(row) => match self.files_at(at).hand_over(row) {
                Some((place, file)) => self.send_direct(&place, file),
                None => Task::none(),
            },
            SendFilesMsg::Found(found) => self.look_at_files(at, found),
            SendFilesMsg::Dropped(path) => {
                tracing::info!("a file was dropped");
                self.look_at_files(at, Ok(vec![path]))
            }
            SendFilesMsg::LookedAt(found) => {
                if let Some(place) = self.files_go(at) {
                    self.files_at(at).add(place, found);
                }
                Task::none()
            }
            SendFilesMsg::Earlier(row) => {
                self.files_at(at).send_earlier(row);
                Task::none()
            }
            SendFilesMsg::Rename(row, name) => {
                self.files_at(at).rename(row, name);
                Task::none()
            }
            SendFilesMsg::Remove(row) => {
                self.files_at(at).remove(row);
                Task::none()
            }
            SendFilesMsg::Send => {
                let first = self.files_at(at).start();
                first.map_or_else(Task::none, |path| read_file(at, path))
            }
            SendFilesMsg::Smaller(on) => {
                self.files_at(at).make_smaller(on);
                Task::none()
            }
            SendFilesMsg::Read(Ok(file)) => {
                let files = self.files_at(at);
                let file = files.named(file);
                match files.shrinks(&file) {
                    Some(kind) => self.shrink_file(at, kind, file),
                    None => self.send_read_file(at, file),
                }
            }
            SendFilesMsg::Shrunk(file) => {
                self.files_at(at).shrinking = None;
                self.send_read_file(at, file)
            }
            SendFilesMsg::Sent {
                reply,
                result: Ok(()),
            } => {
                tracing::info!("file sent");
                if let Some((draft, answered)) = reply {
                    self.core.reply_sent(&draft, &answered);
                    self.show_reply_of(&draft);
                }
                let next = self.files_at(at).sent();
                next.map_or_else(Task::none, |path| read_file(at, path))
            }
            SendFilesMsg::Read(Err(why))
            | SendFilesMsg::Sent {
                result: Err(why), ..
            } => {
                tracing::warn!(%why, "file not sent");
                self.files_at(at).failed(why);
                Task::none()
            }
        }
    }

    /// Where files go now: the open room or its open thread, or what the window of its own has.
    /// `None` where nothing can be written.
    fn files_go(&mut self, at: At) -> Option<Place> {
        if !matches!(self.session, Held::SignedIn(_)) {
            return None;
        }
        match at {
            At::Main => {}
            At::Window(OwnWindow::Thread) => {
                let kept = self.core.kept_thread().snapshot();
                return Some(Place {
                    room: kept.room.clone()?,
                    thread: Some(kept.root.clone()?),
                });
            }
            At::Window(OwnWindow::Room) => {
                return Some(Place {
                    room: self.core.kept_room().snapshot().room.clone()?,
                    thread: None,
                });
            }
        }
        self.gui.composer_area().draft()?;
        Some(Place {
            room: self.gui.open_room_id()?.clone(),
            thread: self.gui.timeline_area().thread_root().cloned(),
        })
    }

    /// Find out which of `files` can be sent, to put them on the card.
    fn look_at_files(&mut self, at: At, files: Result<Vec<PathBuf>, String>) -> Task<Message> {
        let Some(place) = self.files_go(at) else {
            tracing::debug!("files ignored: there is no room to send them to");
            return Task::none();
        };
        let any_size = self.core.may_send_direct(&place.room);
        let files = match files {
            Ok(files) if files.is_empty() => return Task::none(),
            Ok(files) => {
                self.composer_at(at).clear_notice();
                files
            }
            Err(why) => {
                tracing::warn!(%why, "no file attached");
                self.composer_at(at).fail(why);
                return Task::none();
            }
        };
        let look = async move {
            let mut found = Vec::with_capacity(files.len());
            for path in files {
                let file = if any_size {
                    photon_native::files::find_file_of_any_size(path).await
                } else {
                    photon_native::files::find_file(path).await
                };
                found.push(file.map_err(|error| error.to_string()));
            }
            found
        };
        Task::perform(look, move |found| {
            at.files(SendFilesMsg::LookedAt(found))
        })
    }

    /// Make the picture or video just read smaller, and go on.
    fn shrink_file(&mut self, at: At, kind: Shrinks, file: ChosenFile) -> Task<Message> {
        let ChosenFile { filename, bytes } = file;
        let smaller = match kind {
            Shrinks::Picture => self.core.smaller_picture(filename, bytes),
            Shrinks::Video => {
                self.files_at(at).shrinking = Some(0);
                self.core.smaller_video(filename, bytes)
            }
        };
        Task::perform(smaller, move |(filename, bytes)| {
            at.files(SendFilesMsg::Shrunk(ChosenFile { filename, bytes }))
        })
    }

    /// Send the file just read where the card said it goes.
    fn send_read_file(&mut self, at: At, file: ChosenFile) -> Task<Message> {
        let Some((place, caption)) = self.files_at(at).next_goes() else {
            return Task::none();
        };
        // The core sends to the open room, and to what the other windows keep.
        let stayed = self.files_go(at).is_some_and(|now| match at {
            At::Main => now.room == place.room,
            At::Window(_) => now == place,
        });
        if !stayed {
            self.files_at(at).failed(tr(ROOM_CHANGED).to_owned());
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
        let file = FileToSend {
            filename: file.filename,
            bytes: file.bytes,
            caption,
            thread_root: place.thread,
            in_reply_to: reply.as_ref().map(|(_, answered)| answered.clone()),
        };
        let send = match at {
            At::Main => self.core.send_file(session, file),
            At::Window(OwnWindow::Thread) => self.core.send_file_to_kept_thread(session, file),
            At::Window(OwnWindow::Room) => self.core.send_file_to_kept_room(session, file),
        };
        Task::perform(send, move |sent| {
            at.files(SendFilesMsg::Sent {
                reply,
                result: sent.map_err(|error| error.to_string()),
            })
        })
    }
}

fn read_file(at: At, path: PathBuf) -> Task<Message> {
    let read = async move {
        let file = photon_native::files::read_file(path).await;
        file.map_err(|error| error.to_string())
    };
    Task::perform(read, move |file| at.files(SendFilesMsg::Read(file)))
}

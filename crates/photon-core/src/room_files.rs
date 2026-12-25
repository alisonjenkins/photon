//! The list of a room's files, served through `RoomFilesApi`.
//!
//! Opening a list bumps a generation, so a part that arrives for the list before is dropped.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use photon_api::EventId;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::UserId;
use photon_api::room_files::RoomFile;
use photon_api::room_files::RoomFilesState;
use photon_api::room_files::RoomFilesVm;
use photon_client::ItemContent;
use photon_client::Media;
use photon_client::RoomFilesPart;
use photon_client::SentFile;

use crate::client_port::ClientPortError;
use crate::local_time::Clock;
use crate::present::attachment_of;
use crate::present::doubt_about;
use crate::request_ui_wake;

/// The open list.
#[derive(Debug)]
pub struct RoomFilesShared {
    vm: Observable<Option<RoomFilesVm>>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    generation: u64,
    room: Option<RoomId>,
    files: Vec<RoomFile>,
    /// What each file needs to be fetched: a bare key lacks the encryption details.
    media: Vec<Media>,
    /// Where the next part starts.
    next: Option<String>,
    /// How far the list is read; `None` while it is closed.
    read: Option<RoomFilesState>,
}

/// A part to read.
pub struct Part {
    pub generation: u64,
    pub room: RoomId,
    pub from: Option<String>,
}

impl RoomFilesShared {
    #[must_use]
    pub fn new() -> Self {
        Self {
            vm: Observable::new(None, request_ui_wake),
            state: Mutex::default(),
        }
    }

    pub const fn vm(&self) -> &Observable<Option<RoomFilesVm>> {
        &self.vm
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Open the list of `room`, empty.
    pub fn open(&self, room: &RoomId) -> Part {
        let mut state = self.state();
        *state = State {
            generation: state.generation.wrapping_add(1),
            room: Some(room.clone()),
            read: Some(RoomFilesState::Reading),
            ..State::default()
        };
        let part = Part {
            generation: state.generation,
            room: room.clone(),
            from: None,
        };
        self.publish(&state);
        drop(state);
        part
    }

    /// The next part of the open list; `None` when there is nothing to ask for.
    pub fn more(&self) -> Option<Part> {
        let mut state = self.state();
        if !matches!(
            state.read,
            Some(RoomFilesState::More | RoomFilesState::Failed)
        ) {
            return None;
        }
        let part = Part {
            generation: state.generation,
            room: state.room.clone()?,
            from: state.next.clone(),
        };
        state.read = Some(RoomFilesState::Reading);
        self.publish(&state);
        drop(state);
        Some(part)
    }

    /// The part asked for by the list of `generation` arrived, or could not be read.
    pub fn arrived(
        &self,
        generation: u64,
        answer: Result<RoomFilesPart, ClientPortError>,
        clock: &Clock,
    ) {
        let mut state = self.state();
        if state.generation != generation {
            tracing::debug!("a part of a closed file list was dropped");
            return;
        }
        match answer {
            Ok(part) => {
                state.read = Some(if part.next.is_some() {
                    RoomFilesState::More
                } else {
                    RoomFilesState::All
                });
                state.next = part.next;
                for file in part.files {
                    state.media.extend(media(&file.content).cloned());
                    state.files.extend(row(&file, clock));
                }
            }
            Err(error) => {
                tracing::warn!(%error, "a room's files were not read");
                state.read = Some(RoomFilesState::Failed);
            }
        }
        self.publish(&state);
        drop(state);
    }

    /// Close the list; a part still on its way is dropped.
    pub fn close(&self) {
        let mut state = self.state();
        if state.read.is_none() {
            return;
        }
        *state = State {
            generation: state.generation.wrapping_add(1),
            ..State::default()
        };
        self.publish(&state);
        drop(state);
    }

    /// The listed file named `key`, with what fetching it takes.
    pub fn media_for(&self, key: &str) -> Option<Media> {
        let state = self.state();
        state.media.iter().find(|media| media.key() == key).cloned()
    }

    fn publish(&self, state: &State) {
        let vm = state.room.clone().zip(state.read).map(|(room, read)| RoomFilesVm {
            room,
            files: Arc::from(state.files.as_slice()),
            state: read,
        });
        self.vm.publish(vm);
    }
}

const fn media(content: &ItemContent) -> Option<&Media> {
    match content {
        ItemContent::Audio { media, .. }
        | ItemContent::Image { media, .. }
        | ItemContent::Video { media, .. }
        | ItemContent::Voice { media, .. }
        | ItemContent::File { media, .. } => Some(media),
        _ => None,
    }
}

fn row(file: &SentFile, clock: &Clock) -> Option<RoomFile> {
    let at = file.timestamp_ms;
    let sender = &file.sender;
    Some(RoomFile {
        event: EventId::new(file.event_id.as_str()),
        sender: Arc::from(sender.display_name.as_deref().unwrap_or(&sender.user_id)),
        sender_id: UserId::new(sender.user_id.as_str()),
        when: format!("{}, {}", clock.day(at), clock.time(at)).into(),
        attachment: attachment_of(&file.content)?,
        trust: doubt_about(&file.decryption),
    })
}

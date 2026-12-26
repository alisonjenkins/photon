//! Files handed straight to somebody, served through `DirectFilesApi` (spec 021 B78).
//!
//! The offer names the file and nothing else. Once the other person takes it, the two devices
//! tell each other, encrypted, where they are and which keys they will use, and the file goes
//! over a connection between them ([`photon_platform::direct_link`]). The one who gets it says
//! how much is written, so that neither side runs ahead of the other.

pub mod moving;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use futures_channel::mpsc::UnboundedReceiver;
use futures_channel::mpsc::UnboundedSender;
use futures_channel::mpsc::unbounded;
use futures_util::future::AbortHandle;
use futures_util::future::AbortRegistration;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::direct_files::DirectFileFailed;
use photon_api::direct_files::DirectFileId;
use photon_api::direct_files::DirectFileState;
use photon_api::direct_files::DirectFileVm;
use photon_api::timeline::NotificationKind;
use photon_api::timeline::NotificationVm;
use photon_client::DirectPeer;
use photon_client::HeardDirectWord;
use photon_matrixrtc::direct_word::DirectStep;
use photon_platform::direct_link::DirectLinks;
use photon_text::tr;

use crate::download_name::safe_name;
use crate::request_ui_wake;

/// The body of the notification about an offer.
pub const OFFERED: &str = "Someone wants to send you a file";
/// The most offers of one person that wait for the user. More are not shown.
const MOST_OFFERS: usize = 5;

/// A step, and the device it came from.
pub type Heard = (String, DirectStep);

struct Row {
    vm: DirectFileVm,
    /// The other person, and the devices they may speak from.
    peer: DirectPeer,
    /// Hands the task that moves the file what the other side says.
    words: Option<UnboundedSender<Heard>>,
    stop: Option<AbortHandle>,
}

/// A file the user takes, and what the task that gets it needs.
pub struct Accepted {
    pub vm: DirectFileVm,
    pub peer: DirectPeer,
    pub heard: UnboundedReceiver<Heard>,
    pub stop: AbortRegistration,
}

/// What ending a file leaves to be told to the other side.
pub struct Ended {
    pub peer: DirectPeer,
    pub room: RoomId,
}

/// The files on their way.
pub struct DirectFilesShared {
    vm: Observable<Arc<[DirectFileVm]>>,
    rows: Mutex<Vec<Row>>,
    links: Mutex<Option<Arc<dyn DirectLinks>>>,
}

impl std::fmt::Debug for DirectFilesShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DirectFilesShared")
            .field("vm", &self.vm)
            .finish_non_exhaustive()
    }
}

impl DirectFilesShared {
    pub fn new() -> Self {
        Self {
            vm: Observable::new(Arc::default(), request_ui_wake),
            rows: Mutex::default(),
            links: Mutex::default(),
        }
    }

    pub const fn vm(&self) -> &Observable<Arc<[DirectFileVm]>> {
        &self.vm
    }

    pub fn use_links(&self, links: Arc<dyn DirectLinks>) {
        *self.links.lock().unwrap_or_else(PoisonError::into_inner) = Some(links);
    }

    /// What connects the computers, where there is such a thing.
    pub fn links(&self) -> Option<Arc<dyn DirectLinks>> {
        self.links
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn rows(&self) -> MutexGuard<'_, Vec<Row>> {
        self.rows.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn publish(&self, rows: &[Row]) {
        self.vm.publish(rows.iter().map(|row| row.vm.clone()).collect());
    }

    /// The user offers a file. Gives what the other side will say, and what stops the work.
    pub fn offer(&self, vm: DirectFileVm) -> (UnboundedReceiver<Heard>, AbortRegistration) {
        let (words, heard) = unbounded();
        let (stop, registration) = AbortHandle::new_pair();
        let mut rows = self.rows();
        rows.push(Row {
            vm,
            peer: DirectPeer {
                user_id: String::new(),
                devices: Vec::new(),
            },
            words: Some(words),
            stop: Some(stop),
        });
        self.publish(&rows);
        drop(rows);
        (heard, registration)
    }

    /// The file `id` goes to `peer`.
    pub fn goes_to(&self, id: &DirectFileId, peer: DirectPeer) {
        if let Some(row) = self.rows().iter_mut().find(|row| row.vm.id == *id) {
            row.peer = peer;
        }
    }

    /// The user takes the file `id` that somebody offers. Gives as [`Self::offer`], and the
    /// file; `None` when it is not offered any more.
    pub fn accept(&self, id: &DirectFileId) -> Option<Accepted> {
        let mut rows = self.rows();
        let row = rows
            .iter_mut()
            .find(|row| row.vm.id == *id && row.vm.state == DirectFileState::Offered)?;
        let (words, heard) = unbounded();
        let (handle, stop) = AbortHandle::new_pair();
        row.words = Some(words);
        row.stop = Some(handle);
        row.vm.state = DirectFileState::Connecting;
        let accepted = Accepted {
            vm: row.vm.clone(),
            peer: row.peer.clone(),
            heard,
            stop,
        };
        self.publish(&rows);
        drop(rows);
        Some(accepted)
    }

    /// The file `id` is now this far.
    pub fn is_at(&self, id: &DirectFileId, state: DirectFileState) {
        let mut rows = self.rows();
        let Some(row) = rows.iter_mut().find(|row| row.vm.id == *id) else {
            return;
        };
        row.vm.state = state;
        if row.vm.is_over() {
            row.words = None;
            row.stop = None;
        }
        self.publish(&rows);
        drop(rows);
    }

    /// Takes the file `id` off the list and stops what is done for it. Gives whom to tell,
    /// unless it was over.
    pub fn end(&self, id: &DirectFileId) -> Option<Ended> {
        let mut rows = self.rows();
        let at = rows.iter().position(|row| row.vm.id == *id)?;
        let row = rows.remove(at);
        self.publish(&rows);
        drop(rows);
        if let Some(stop) = row.stop {
            stop.abort();
        }
        let tell = !row.vm.is_over() && !row.peer.devices.is_empty();
        tell.then_some(Ended {
            peer: row.peer,
            room: row.vm.room,
        })
    }

    /// Takes in what another device says. Gives the notification of a new offer.
    pub fn heard(&self, heard: HeardDirectWord, chat: Option<Arc<str>>) -> Option<NotificationVm> {
        let HeardDirectWord {
            user_id,
            device_id,
            name,
            word,
        } = heard;
        let id = DirectFileId::new(word.id);
        let room = RoomId::new(word.room_id);
        let mut rows = self.rows();
        if let DirectStep::Offer { name: file, bytes } = word.step {
            let of_theirs = rows.iter().filter(|row| {
                row.vm.state == DirectFileState::Offered && row.peer.user_id == user_id
            });
            if self.links().is_none()
                || of_theirs.count() >= MOST_OFFERS
                || rows.iter().any(|row| row.vm.id == id)
            {
                tracing::info!("an offer of a file is not shown");
                return None;
            }
            let title = chat.unwrap_or_else(|| name.as_str().into());
            rows.push(Row {
                vm: DirectFileVm {
                    id,
                    room: room.clone(),
                    file: safe_name(&file).into(),
                    bytes,
                    from: Some(name.into()),
                    state: DirectFileState::Offered,
                },
                peer: DirectPeer {
                    user_id,
                    devices: vec![device_id],
                },
                words: None,
                stop: None,
            });
            self.publish(&rows);
            drop(rows);
            return Some(NotificationVm {
                room,
                title: title.to_string(),
                body: tr(OFFERED).to_owned(),
                kind: NotificationKind::File,
            });
        }
        let at = rows.iter().position(|row| {
            row.vm.id == id
                && row.vm.room == room
                && row.peer.user_id == user_id
                && row.peer.devices.contains(&device_id)
        })?;
        let row = rows.get(at)?;
        if let Some(words) = &row.words {
            // The task lives as long as the row has this.
            let _ = words.unbounded_send((device_id, word.step));
        } else if row.vm.state == DirectFileState::Offered {
            // Taken back, or taken on another device of the user.
            rows.remove(at);
            self.publish(&rows);
        }
        drop(rows);
        None
    }

    /// Stops everything and forgets it, so the next account starts clean.
    pub fn clear(&self) {
        let mut rows = self.rows();
        for row in rows.drain(..) {
            if let Some(stop) = row.stop {
                stop.abort();
            }
        }
        self.publish(&rows);
        drop(rows);
    }
}

/// Says how the file `id` ended.
pub fn over(
    shared: &DirectFilesShared,
    id: &DirectFileId,
    end: Result<DirectFileState, DirectFileFailed>,
) {
    let state = end.unwrap_or_else(|why| {
        tracing::info!(?why, "a file did not get there");
        DirectFileState::Failed(why)
    });
    shared.is_at(id, state);
}

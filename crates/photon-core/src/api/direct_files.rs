//! [`DirectFilesApi`](photon_api) for [`Core`].

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use futures_channel::mpsc::UnboundedReceiver;
use futures_util::StreamExt as _;
use futures_util::future::Abortable;
use futures_util::future::Either;
use futures_util::future::select;
use photon_api::Observable;
use photon_api::RoomId;
use photon_api::direct_files::DirectFileFailed;
use photon_api::direct_files::DirectFileId;
use photon_api::direct_files::DirectFileState;
use photon_api::direct_files::DirectFileVm;
use photon_api::direct_files::DirectFilesApi;
use photon_api::media::SavedFile;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use photon_client::DirectPeer;
use photon_matrixrtc::direct_word::DirectStep;
use photon_matrixrtc::direct_word::DirectWord;
use photon_platform::direct_link::DirectLink;
use photon_platform::direct_link::DirectLinks;
use photon_platform::maybe_send::MaybeSend;
use photon_platform::maybe_send::MaybeSync;
use tracing::Instrument as _;

use crate::Core;
use crate::client_port::DirectFilesPort;
use crate::direct_files::Accepted;
use crate::direct_files::DirectFilesShared;
use crate::direct_files::Heard;
use crate::direct_files::moving;
use crate::direct_files::moving::Source;
use crate::direct_files::over;
use crate::runtime::sleep;

/// How long the one who offered a file has to answer once it is accepted.
const ANSWER_TIME: Duration = Duration::from_mins(1);

impl<P: DirectFilesPort + Clone + Send + Sync + 'static> DirectFilesApi for Core<P> {
    fn direct_files(&self) -> &Observable<Arc<[DirectFileVm]>> {
        self.direct_files.vm()
    }

    fn may_send_direct(&self, room: &RoomId) -> bool {
        self.direct_files.links().is_some() && self.rooms.is_direct(room.as_str())
    }

    fn send_direct(
        &self,
        _: &Session<SignedIn>,
        room: &RoomId,
        path: PathBuf,
        file: String,
        bytes: u64,
    ) -> BoxFuture<()> {
        let (Some(links), Some(id)) = (self.direct_files.links(), draw_id()) else {
            return Box::pin(std::future::ready(()));
        };
        let shared = Arc::clone(&self.direct_files);
        let vm = DirectFileVm {
            id: id.clone(),
            room: room.clone(),
            file: file.as_str().into(),
            bytes,
            from: None,
            state: DirectFileState::Waiting,
        };
        let (mut heard, stop) = shared.offer(vm);
        let talk = Talk {
            port: self.port.clone(),
            shared: Arc::clone(&shared),
            id: id.clone(),
            room: room.clone(),
        };
        let strip = self.strips_photo_details();
        let work = async move {
            let end = match moving::open(path, strip).await {
                Ok(source) => talk.give(&*links, &mut heard, source, file, bytes).await,
                Err(why) => Err(why),
            };
            over(&shared, &id, end.map(|()| DirectFileState::Done(None)));
        }
        .instrument(tracing::info_span!("direct_files.send", bytes));
        Box::pin(async move {
            // Stopped by the user, who took it off the list.
            let _ = Abortable::new(work, stop).await;
        })
    }

    fn accept_direct(&self, _: &Session<SignedIn>, id: &DirectFileId) -> BoxFuture<()> {
        let shared = Arc::clone(&self.direct_files);
        let nothing = || Box::pin(std::future::ready(()));
        let Some(links) = shared.links() else {
            return nothing();
        };
        let Some(accepted) = shared.accept(id) else {
            return nothing();
        };
        let Accepted {
            vm,
            peer,
            mut heard,
            stop,
        } = accepted;
        let dir = self.media.downloads();
        let bytes = vm.bytes;
        let talk = Talk {
            port: self.port.clone(),
            shared: Arc::clone(&shared),
            id: vm.id.clone(),
            room: vm.room.clone(),
        };
        let work = async move {
            let end = talk.take(&*links, &mut heard, &vm, &peer, dir).await;
            if end.is_err() {
                // They would else wait, or go on sending.
                talk.tell(&peer, peer.devices.clone(), DirectStep::End).await;
            }
            over(&shared, &vm.id, end.map(|saved| DirectFileState::Done(Some(saved))));
        }
        .instrument(tracing::info_span!("direct_files.accept", bytes));
        Box::pin(async move {
            let _ = Abortable::new(work, stop).await;
        })
    }

    fn end_direct(&self, id: &DirectFileId) -> BoxFuture<()> {
        let Some(ended) = self.direct_files.end(id) else {
            return Box::pin(std::future::ready(()));
        };
        let talk = Talk {
            port: self.port.clone(),
            shared: Arc::clone(&self.direct_files),
            id: id.clone(),
            room: ended.room,
        };
        Box::pin(async move {
            let devices = ended.peer.devices.clone();
            talk.tell(&ended.peer, devices, DirectStep::End).await;
        })
    }
}

impl<P: DirectFilesPort> Core<P> {
    /// Take in what other devices said of files since the last call, and tell the user of new
    /// offers.
    pub(crate) fn hear_of_direct_files(&self) {
        while let Some(heard) = self.port.poll_direct_word() {
            let chat = self.rooms.name_of(&heard.word.room_id);
            if let Some(notice) = self.direct_files.heard(heard, chat) {
                self.events.notify(notice);
            }
        }
    }
}

/// An id nobody can guess, so that nobody speaks for another offer; `None` where the system
/// gives none.
fn draw_id() -> Option<DirectFileId> {
    use std::fmt::Write as _;
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes)
        .inspect_err(|error| tracing::warn!(%error, "no id for a file"))
        .ok()?;
    let id = bytes.iter().fold(String::new(), |mut id, byte| {
        // Writing to a string does not fail.
        let _ = write!(id, "{byte:02x}");
        id
    });
    Some(DirectFileId::new(id))
}

/// Waits until the other side ends it.
async fn ended(heard: &mut UnboundedReceiver<Heard>) {
    while let Some((_, step)) = heard.next().await {
        if step == DirectStep::End {
            return;
        }
    }
    // Nobody can say anything any more, which is not the same as ending it.
    std::future::pending::<()>().await;
}

/// `work`, unless the other side ends it first.
async fn unless_ended<T>(
    work: impl Future<Output = Result<T, DirectFileFailed>>,
    heard: &mut UnboundedReceiver<Heard>,
) -> Result<T, DirectFileFailed> {
    let work = std::pin::pin!(work);
    let ended = std::pin::pin!(ended(heard));
    match select(work, ended).await {
        Either::Left((done, _)) => done,
        Either::Right(_) => Err(DirectFileFailed::Refused),
    }
}

/// What both sides of one file need.
struct Talk<P> {
    port: P,
    shared: Arc<DirectFilesShared>,
    id: DirectFileId,
    room: RoomId,
}

impl<P: DirectFilesPort + MaybeSync> Talk<P> {
    async fn tell(&self, peer: &DirectPeer, devices: Vec<String>, step: DirectStep) -> bool {
        if devices.is_empty() {
            return true;
        }
        let word = DirectWord {
            id: self.id.as_str().to_owned(),
            room_id: self.room.as_str().to_owned(),
            step,
        };
        let told = self
            .port
            .send_direct_word(peer.user_id.clone(), devices, word)
            .await;
        if let Err(error) = &told {
            tracing::warn!(%error, "the other side was not told of a file");
        }
        told.is_ok()
    }

    /// Says how much is there, each time a thousandth more is.
    fn meter(&self, bytes: u64) -> impl FnMut(u64) + MaybeSend + use<P> {
        let shared = Arc::clone(&self.shared);
        let id = self.id.clone();
        let mut shown = 0_u64;
        move |there| {
            if there.saturating_sub(shown) >= bytes / 1000 {
                shown = there;
                shared.is_at(&id, DirectFileState::Moving(there));
            }
        }
    }

    async fn give(
        &self,
        links: &dyn DirectLinks,
        heard: &mut UnboundedReceiver<Heard>,
        source: Source,
        file: String,
        bytes: u64,
    ) -> Result<(), DirectFileFailed> {
        let peer = self.port.direct_peer(self.room.as_str().to_owned()).await;
        let peer = peer.map_err(|error| {
            tracing::warn!(%error, "nobody to send the file to");
            DirectFileFailed::NoDevice
        })?;
        self.shared.goes_to(&self.id, peer.clone());
        let offer = DirectStep::Offer { name: file, bytes };
        if !self.tell(&peer, peer.devices.clone(), offer).await {
            return Err(DirectFileFailed::NoDevice);
        }
        let mut rest = peer.devices.clone();
        let (device, words) = loop {
            match heard.next().await {
                Some((device, DirectStep::Accept { words })) => break (device, words),
                Some((device, DirectStep::End)) => {
                    rest.retain(|other| *other != device);
                    self.tell(&peer, rest, DirectStep::Taken).await;
                    return Err(DirectFileFailed::Refused);
                }
                Some(_) => {}
                None => return Err(DirectFileFailed::Away),
            }
        };
        rest.retain(|other| *other != device);
        self.tell(&peer, rest, DirectStep::Taken).await;
        self.shared.is_at(&self.id, DirectFileState::Connecting);
        let devices = vec![device];
        let sending = async {
            let servers = self.port.address_servers().await;
            let (answer, link) = links
                .answer(words, servers)
                .await
                .map_err(|_| DirectFileFailed::NoConnection)?;
            let answer = DirectStep::Answer { words: answer };
            if !self.tell(&peer, devices.clone(), answer).await {
                return Err(DirectFileFailed::Away);
            }
            moving::give(&*link, source, bytes, self.meter(bytes)).await
        };
        let sent = unless_ended(sending, heard).await;
        if sent.is_err() {
            self.tell(&peer, devices, DirectStep::End).await;
        }
        sent
    }

    async fn take(
        &self,
        links: &dyn DirectLinks,
        heard: &mut UnboundedReceiver<Heard>,
        vm: &DirectFileVm,
        peer: &DirectPeer,
        dir: Option<PathBuf>,
    ) -> Result<SavedFile, DirectFileFailed> {
        let dir = dir.ok_or(DirectFileFailed::NotWritten)?;
        let servers = self.port.address_servers().await;
        let (words, connect) = links
            .offer(servers)
            .await
            .map_err(|_| DirectFileFailed::NoConnection)?;
        let accept = DirectStep::Accept { words };
        if !self.tell(peer, peer.devices.clone(), accept).await {
            return Err(DirectFileFailed::Away);
        }
        let link = connect(answer_in(heard).await?).map_err(|_| DirectFileFailed::NoConnection)?;
        let name = vm.file.to_string();
        let meter = self.meter(vm.bytes);
        let link: &dyn DirectLink = &*link;
        unless_ended(moving::take(link, dir, name, vm.bytes, meter), heard).await
    }
}

/// What the one who offered the file says about how to reach them.
async fn answer_in(heard: &mut UnboundedReceiver<Heard>) -> Result<String, DirectFileFailed> {
    let answer = std::pin::pin!(async {
        loop {
            match heard.next().await {
                Some((_, DirectStep::Answer { words })) => return Ok(words),
                Some((_, DirectStep::End | DirectStep::Taken)) => {
                    return Err(DirectFileFailed::Refused);
                }
                Some(_) => {}
                None => return Err(DirectFileFailed::Away),
            }
        }
    });
    match select(answer, std::pin::pin!(sleep(ANSWER_TIME))).await {
        Either::Left((answer, _)) => answer,
        Either::Right(_) => Err(DirectFileFailed::Away),
    }
}

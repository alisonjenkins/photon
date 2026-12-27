//! [`PackEditorApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::Observable;
use photon_api::RoomId;
use photon_api::pack_editor::PackEdit;
use photon_api::pack_editor::PackEditorApi;
use photon_api::pack_editor::PackFailure;
use photon_api::pack_editor::PackFile;
use photon_api::pack_editor::RoomPacksVm;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::ImagePacksPort;
use crate::pack_editor;
use crate::pack_editor::Change;
use crate::rooms::failure_of;
use crate::runtime::unix_now_ms;

const READ: &str = "Reading custom emoji";
const CHANGE: &str = "Changing the pack";

impl<P: ImagePacksPort + Clone + Send + 'static> PackEditorApi for Core<P> {
    fn room_packs(&self) -> &Observable<Option<RoomPacksVm>> {
        self.pack_editor.vm()
    }

    fn open_room_packs(&self, _: &Session<SignedIn>, room: &RoomId) -> BoxFuture<()> {
        let name = self.rooms.name_of(room.as_str()).unwrap_or_default();
        let generation = self.pack_editor.open(room, name);
        let shared = Arc::clone(&self.pack_editor);
        let read = self.port.room_packs(room.to_string());
        Box::pin(
            async move {
                match read.await {
                    Ok(packs) => shared.read(generation, packs),
                    Err(error) => {
                        let failure = failure_of(&error, READ);
                        shared.failed(generation, PackFailure::Server(failure));
                    }
                }
            }
            .instrument(tracing::info_span!("pack_editor.read", room_id = %room)),
        )
    }

    fn close_room_packs(&self) {
        self.pack_editor.close();
    }

    fn new_pack(&self) {
        // The key is never shown. The time makes it one the room does not have.
        self.pack_editor.start(format!("photon-{}", unix_now_ms()));
    }

    fn edit_pack(&self, key: &str) {
        self.pack_editor.edit(key);
    }

    fn change_pack(&self, edit: PackEdit) {
        self.pack_editor.apply(edit);
    }

    fn add_to_pack(&self, _: &Session<SignedIn>, files: Vec<PackFile>) -> Option<BoxFuture<()>> {
        let generation = self.pack_editor.adding()?;
        let shared = Arc::clone(&self.pack_editor);
        let port = self.port.clone();
        let lasts = self.session_lasts();
        Some(Box::pin(
            async move {
                let mut added = Vec::new();
                let mut refused: Vec<Arc<str>> = Vec::new();
                let mut failure = None;
                for file in files {
                    let name: Arc<str> = file.name.as_str().into();
                    let Some(mut fit) = pack_editor::fit(file) else {
                        refused.push(name);
                        continue;
                    };
                    // The next account must not upload what this one chose.
                    if !lasts() {
                        return;
                    }
                    match port.upload_emoji(std::mem::take(&mut fit.bytes)).await {
                        Ok(address) => added.push((fit, address)),
                        Err(error) => {
                            let why = failure_of(&error, CHANGE);
                            failure = Some(PackFailure::Server(why));
                            break;
                        }
                    }
                }
                if !refused.is_empty() && failure.is_none() {
                    failure = Some(PackFailure::Refused(refused.into()));
                }
                tracing::info!(added = added.len(), "pictures for a pack uploaded");
                shared.added(generation, added, failure);
            }
            .instrument(tracing::info_span!("pack_editor.add")),
        ))
    }

    fn leave_pack(&self) {
        self.pack_editor.leave();
    }

    fn save_pack(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let change = self.pack_editor.saving()?;
        Some(self.send_pack(change))
    }

    fn delete_pack(&self, _: &Session<SignedIn>, key: &str) -> Option<BoxFuture<()>> {
        let change = self.pack_editor.deleting(key)?;
        Some(self.send_pack(change))
    }
}

impl<P: ImagePacksPort + Clone + Send + 'static> Core<P> {
    /// Send `change`, and show what the room then has.
    fn send_pack(&self, change: Change) -> BoxFuture<()> {
        let Change {
            generation,
            id,
            was,
            content,
        } = change;
        let shared = Arc::clone(&self.pack_editor);
        let packs = Arc::clone(&self.image_packs);
        let port = self.port.clone();
        let room = id.room_id.clone();
        let span = tracing::info_span!("pack_editor.save", room_id = %room);
        Box::pin(
            async move {
                match port.set_pack(id, was, content).await {
                    Ok(true) => {}
                    Ok(false) => {
                        shared.failed(generation, PackFailure::ChangedMeanwhile);
                        return;
                    }
                    Err(error) => {
                        let failure = failure_of(&error, CHANGE);
                        shared.failed(generation, PackFailure::Server(failure));
                        return;
                    }
                }
                packs.read_anew();
                match port.room_packs(room).await {
                    Ok(packs) => shared.read(generation, packs),
                    Err(error) => {
                        let failure = failure_of(&error, READ);
                        shared.failed(generation, PackFailure::Server(failure));
                    }
                }
            }
            .instrument(span),
        )
    }
}

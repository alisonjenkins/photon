//! [`ImagePacksApi`](photon_api) for [`Core`].

use std::collections::BTreeSet;
use std::sync::Arc;

use photon_api::DraftId;
use photon_api::image_packs::ImagePacksApi;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SignedIn;
use tracing::Instrument;

use crate::Core;
use crate::client_port::ImagePacksPort;
use crate::image_packs;
use crate::mentions;
use crate::runtime::unix_now_ms;
use crate::shortcodes;

impl<P: ImagePacksPort + Clone + Send + 'static> ImagePacksApi for Core<P> {
    fn read_image_packs(
        &self,
        _: &Session<SignedIn>,
        id: &DraftId,
        text: &str,
        caret: usize,
    ) -> Option<BoxFuture<()>> {
        let room = mentions::room_of(id)?.clone();
        let now = unix_now_ms();
        if !shortcodes::is_typing(text, caret) || !self.image_packs.take(&room, now) {
            return None;
        }
        let port = self.port.clone();
        let packs = Arc::clone(&self.image_packs);
        let rooms = Arc::clone(&self.rooms);
        let lasts = self.session_lasts();
        Some(Box::pin(
            async move {
                let used = port.used_packs().await.unwrap_or_else(|error| {
                    tracing::warn!(%error, "the packs used everywhere were not read");
                    BTreeSet::default()
                });
                let near = rooms.with_spaces_over(&room);
                let far = used.iter().map(|pack| pack.room_id.as_str());
                let far = far.filter(|room| rooms.is_joined(room));
                let mut asked: Vec<String> = Vec::new();
                for room in near.iter().map(photon_api::RoomId::as_str).chain(far) {
                    if asked.len() < image_packs::MOST_ROOMS && !asked.iter().any(|at| at == room) {
                        asked.push(room.to_owned());
                    }
                }
                if !lasts() {
                    return;
                }
                match port.image_packs(asked).await {
                    Ok(read) if lasts() => {
                        let name_of = |room: &str| rooms.name_of(room).unwrap_or_default();
                        let offered = image_packs::offered(&read, &used, &near, name_of);
                        tracing::debug!(emoji = offered.len(), "custom emoji read");
                        packs.came(&room, now, offered);
                    }
                    Ok(_) => {}
                    Err(error) => tracing::warn!(%error, "the packs of emoji were not read"),
                }
            }
            .instrument(tracing::info_span!("image_packs.read")),
        ))
    }
}
